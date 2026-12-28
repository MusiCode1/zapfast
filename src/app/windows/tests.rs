//! The main window and the chats' own, drawn headless in one process.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use egui::{Key, Modifiers};
use tokio::sync::mpsc::UnboundedReceiver;

use super::*;
use crate::account::Account;
use crate::app::Conversation;
use crate::backend::{Backend, Command, LinkStatus};
use crate::model::{Chat, Content, Delivery, Gif, GifPage, Message};
use crate::paths::AppDirs;
use crate::settings::{AccountSettings, Settings};

const ANN: &str = "15550001111@s.whatsapp.net";
const BOB: &str = "15550002222@s.whatsapp.net";
const CY: &str = "15550003333@s.whatsapp.net";
const GROUP: &str = "15550001111-1500000000@g.us";

/// What a window last showed: its title, and every text drawn in it.
#[derive(Clone, Debug, Default)]
struct Shown {
    title: String,
    texts: Vec<String>,
}

/// The app with its windows on a desktop, where one of them has the focus.
struct Desk {
    app: App,
    ctx: egui::Context,
    commands: UnboundedReceiver<Command>,
    events: std::sync::mpsc::Sender<Event>,
    front: Rc<Cell<ViewportId>>,
    /// What happens in each chat's window during the next frame.
    input: Rc<RefCell<HashMap<ViewportId, Vec<egui::Event>>>>,
    /// The windows the desktop asks to close.
    closed: Rc<RefCell<Vec<ViewportId>>>,
    shown: Rc<RefCell<HashMap<ViewportId, Shown>>>,
    directory: tempfile::TempDir,
}

fn first() -> AccountId {
    AccountId::first()
}

fn second() -> AccountId {
    AccountId::parse("2").unwrap()
}

fn message(chat: &str, id: &str, text: &str) -> Message {
    Message {
        id: id.into(),
        chat: chat.into(),
        sender: ANN.into(),
        sender_name: None,
        from_me: false,
        timestamp: crate::util::now(),
        content: Content::text(text),
        status: Delivery::None,
        delivered_at: None,
        read_at: None,
        quoted: None,
        reactions: Vec::new(),
        history_order: None,
        edited: false,
        mentions: Vec::new(),
        forwarded: false,
        thumbnail: None,
    }
}

/// Fills an account with chats, latest first, each with one message.
fn fill(account: &mut Account, chats: &[(&str, &str)]) {
    account.link = LinkStatus::Connected;
    for (index, (id, name)) in chats.iter().enumerate() {
        let mut chat = Chat::new((*id).into(), (*name).into());
        chat.last_activity = crate::util::now() - index as i64;
        account.chats.push(chat);
        account.conversations.insert(
            (*id).into(),
            Conversation {
                messages: vec![message(id, "m1", &format!("From {name}"))],
                complete: true,
                requested: true,
                ..Default::default()
            },
        );
    }
}

fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, out)),
        _ => {}
    }
}

fn raw_input(viewport: ViewportId, focused: bool, events: Vec<egui::Event>) -> egui::RawInput {
    let size = if viewport == ViewportId::ROOT {
        egui::vec2(1180.0, 780.0)
    } else {
        SIZE
    };
    let mut input = egui::RawInput {
        viewport_id: viewport,
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        focused,
        events,
        ..Default::default()
    };
    input.viewports.insert(
        viewport,
        egui::ViewportInfo {
            focused: Some(focused),
            ..Default::default()
        },
    );
    input
}

fn press(key: Key, modifiers: Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn unread(chat: &Chat) -> Event {
    let mut chat = chat.clone();
    chat.unread = 1;
    Event::ChatUpdated(Box::new(chat))
}

impl Desk {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::headless(AppDirs::under(directory.path()), Settings::default()).0;
        app.wayland = false;
        let (backend, commands, events) = Backend::recording_with_events();
        app.backend = backend;
        fill(
            &mut app.accounts[0],
            &[(ANN, "Ann"), (BOB, "Bob"), (CY, "Cy"), (GROUP, "Club")],
        );
        let ctx = egui::Context::default();
        app.attach(&ctx);
        let front = Rc::new(Cell::new(ViewportId::ROOT));
        let input = Rc::<RefCell<HashMap<ViewportId, Vec<egui::Event>>>>::default();
        let closed = Rc::<RefCell<Vec<ViewportId>>>::default();
        let shown = Rc::<RefCell<HashMap<ViewportId, Shown>>>::default();
        crate::shared::headless_windows(
            &ctx,
            {
                let (front, input, closed) = (front.clone(), input.clone(), closed.clone());
                move |viewport| {
                    let events = input.borrow_mut().remove(&viewport).unwrap_or_default();
                    let mut raw = raw_input(viewport, front.get() == viewport, events);
                    if closed.borrow().contains(&viewport)
                        && let Some(info) = raw.viewports.get_mut(&viewport)
                    {
                        info.events.push(egui::ViewportEvent::Close);
                    }
                    raw
                }
            },
            {
                let shown = shown.clone();
                move |viewport, builder, output| {
                    let mut drawn = Shown {
                        title: builder.title.clone().unwrap_or_default(),
                        texts: Vec::new(),
                    };
                    for clipped in &output.shapes {
                        texts(&clipped.shape, &mut drawn.texts);
                    }
                    shown.borrow_mut().insert(viewport, drawn);
                }
            },
        );
        let mut desk = Self {
            app,
            ctx,
            commands,
            events,
            front,
            input,
            closed,
            shown,
            directory,
        };
        desk.open(BOB);
        desk
    }

    /// Another linked account, and what it tells its worker.
    fn add_account(&mut self) -> UnboundedReceiver<Command> {
        let mut account = Account::detached(
            &AppDirs::under(self.directory.path()),
            second(),
            AccountSettings::default(),
        )
        .unwrap()
        .0;
        let (backend, commands) = Backend::recording();
        account.backend = backend;
        fill(&mut account, &[(ANN, "Ann at work")]);
        self.app.accounts.push(account);
        commands
    }

    /// One frame of every window, with `events` in the main one.
    fn frame_with(&mut self, events: Vec<egui::Event>) {
        let front = self.front.get();
        let mut input = raw_input(ViewportId::ROOT, front == ViewportId::ROOT, events);
        for chat in &self.app.windows.chats {
            input.viewports.insert(
                chat.viewport(),
                egui::ViewportInfo {
                    focused: Some(front == chat.viewport()),
                    ..Default::default()
                },
            );
        }
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| {
            app.background_frame(ui.ctx());
            app.frame_ui(ui);
        });
        output.textures_delta.clear();
        self.closed.borrow_mut().clear();
        assert!(!self.app.in_chat_window(), "the main window is in place");
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame_with(Vec::new());
        }
    }

    fn act(&mut self, action: Action) {
        self.app.actions.push(action);
        self.settle();
    }

    fn open(&mut self, chat: &str) {
        self.act(Action::OpenChat(chat.into()));
    }

    /// Opens `chat` in its own window, which takes the focus.
    fn open_apart(&mut self, chat: &str) -> u64 {
        self.act(Action::OpenChatWindow(chat.into()));
        let account = self.app.account().id.clone();
        let id = self.app.showing(&account, chat).expect("its own window");
        self.focus(Some(id));
        id
    }

    fn viewport(&self, id: u64) -> ViewportId {
        self.app
            .windows
            .chat(id)
            .expect("an open window")
            .viewport()
    }

    /// Gives the focus to a chat's window, or to the main one.
    fn focus(&mut self, window: Option<u64>) {
        let viewport = window.map_or(ViewportId::ROOT, |id| self.viewport(id));
        self.front.set(viewport);
        self.settle();
    }

    /// Runs `events` in the window that has the focus.
    fn input(&mut self, events: Vec<egui::Event>) {
        if self.front.get() == ViewportId::ROOT {
            self.frame_with(events);
        } else {
            self.input.borrow_mut().insert(self.front.get(), events);
            self.frame_with(Vec::new());
        }
        self.settle();
    }

    fn write(&mut self, text: &str) {
        self.input(vec![egui::Event::Text(text.into())]);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.input(vec![press(key, modifiers)]);
    }

    fn window(&self, id: u64) -> &Window {
        &self.app.windows.chat(id).expect("an open window").window
    }

    fn close(&mut self, id: u64) {
        let viewport = self.viewport(id);
        self.closed.borrow_mut().push(viewport);
        self.frame_with(Vec::new());
        self.settle();
    }

    fn shown(&self, id: u64) -> Shown {
        self.shown.borrow()[&self.viewport(id)].clone()
    }

    fn send(&mut self, event: Event) {
        self.events.send(event).unwrap();
        self.settle();
    }

    fn sent(&mut self) -> Vec<Command> {
        drain(&mut self.commands)
    }
}

fn drain(commands: &mut UnboundedReceiver<Command>) -> Vec<Command> {
    std::iter::from_fn(|| commands.try_recv().ok()).collect()
}

fn reads(commands: &[Command]) -> Vec<&str> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::MarkRead { chat, .. } => Some(chat.as_str()),
            _ => None,
        })
        .collect()
}

fn texts_sent(commands: &[Command]) -> Vec<(&str, &str)> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::SendText { chat, text, .. } => Some((chat.as_str(), text.as_str())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_chat_has_one_window_and_takes_its_text_along() {
    let mut desk = Desk::new();
    desk.write("unsent");
    assert_eq!(desk.app.window.composer, "unsent");

    let bob = desk.open_apart(BOB);
    assert_eq!(desk.app.window.open_chat, None, "the main window leaves it");
    assert_eq!(desk.window(bob).open_chat.as_deref(), Some(BOB));
    assert_eq!(desk.window(bob).composer, "unsent");
    let shown = desk.shown(bob);
    assert_eq!(shown.title, "Bob");
    assert!(shown.texts.iter().any(|text| text.contains("From Bob")));

    // Opening it again, from the list or in a window, brings that one forward.
    desk.focus(None);
    desk.open(CY);
    for action in [
        Action::OpenChat(BOB.into()),
        Action::OpenChatWindow(BOB.into()),
        Action::OpenMessage {
            chat: BOB.into(),
            message: "m1".into(),
        },
    ] {
        desk.act(action);
        assert_eq!(desk.app.windows.chats.len(), 1);
        assert_eq!(desk.app.window.open_chat.as_deref(), Some(CY));
    }
    // One is raised once, not with every frame after.
    assert!(!desk.app.windows.chats[0].raise);
}

#[test]
fn each_window_keeps_its_own_text_cursor_and_selection() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    desk.write("held");
    desk.focus(None);
    desk.write("main");
    assert_eq!(desk.window(ann).composer, "held");
    assert_eq!(desk.app.window.composer, "main");

    // The cursor of one stays where it was while the other is typed in.
    desk.focus(Some(ann));
    desk.press(Key::ArrowLeft, Modifiers::NONE);
    desk.focus(None);
    desk.write("s");
    desk.focus(Some(ann));
    desk.write("p");
    assert_eq!(desk.window(ann).composer, "helpd");
    assert_eq!(desk.app.window.composer, "mains");

    // So does what is selected in it.
    desk.press(Key::ArrowLeft, Modifiers::SHIFT);
    desk.focus(None);
    desk.write("t");
    desk.focus(Some(ann));
    desk.write("e");
    assert_eq!(desk.window(ann).composer, "heled");
    assert_eq!(desk.app.window.composer, "mainst");
}

#[test]
fn each_window_copies_its_own_messages() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    let rows = |window: &Window| -> Vec<String> {
        let rows = window.copy_rows.lock().unwrap();
        rows.iter().map(|row| row.body.clone()).collect()
    };
    let main = rows(&desk.app.window);
    let own = rows(desk.window(ann));
    assert!(main.iter().any(|row| row.contains("From Bob")), "{main:?}");
    assert!(!main.iter().any(|row| row.contains("From Ann")), "{main:?}");
    assert!(own.iter().any(|row| row.contains("From Ann")), "{own:?}");
    assert!(!own.iter().any(|row| row.contains("From Bob")), "{own:?}");
}

#[test]
fn a_message_is_read_in_the_window_that_has_the_focus() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    desk.focus(None);
    let chat = |desk: &Desk, id: &str| desk.app.chat(id).unwrap().clone();
    let _ = desk.sent();

    // Shown, but nobody looks: it stays unread, and notifies.
    let update = unread(&chat(&desk, ANN));
    desk.send(update);
    desk.events
        .send(Event::Incoming {
            chat: ANN.into(),
            message: Box::new(message(ANN, "m2", "Hello")),
            notify: true,
        })
        .unwrap();
    desk.frame_with(Vec::new());
    assert_eq!(chat(&desk, ANN).unread, 1);
    assert_eq!(desk.app.pending_notifications.len(), 1);
    let update = unread(&chat(&desk, BOB));
    desk.send(update);
    assert_eq!(chat(&desk, BOB).unread, 0);
    assert_eq!(reads(&desk.sent()), [BOB]);

    // Looking at one window reads only its chat.
    desk.focus(Some(ann));
    assert_eq!(reads(&desk.sent()), [ANN]);
    assert!(desk.app.pending_notifications.is_empty());
    let update = unread(&chat(&desk, BOB));
    desk.send(update);
    assert_eq!(chat(&desk, BOB).unread, 1);
    let update = unread(&chat(&desk, ANN));
    desk.send(update);
    assert_eq!(reads(&desk.sent()), [ANN]);
}

#[test]
fn the_phone_hears_of_one_presence_however_the_focus_moves() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    let _ = desk.sent();
    desk.focus(None);
    desk.focus(Some(ann));
    let online = |commands: &[Command]| -> Vec<bool> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::SetOnline(online) => Some(*online),
                _ => None,
            })
            .collect()
    };
    assert_eq!(online(&desk.sent()), [] as [bool; 0]);
    // Another application takes it.
    desk.front.set(ViewportId::from_hash_of("elsewhere"));
    desk.settle();
    std::thread::sleep(FOCUS_MOVES);
    desk.settle();
    assert_eq!(online(&desk.sent()), [false]);
    desk.focus(Some(ann));
    assert_eq!(online(&desk.sent()), [true]);
}

#[test]
fn an_answer_reaches_the_window_that_asked() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    let gif = |id: &str| Gif {
        id: id.into(),
        still: None,
        animated: None,
        animated_source: None,
        mp4: "https://example.test/gif.mp4".into(),
        width: 100,
        height: 100,
    };
    let page = |request, id: &str| Event::Gifs {
        query: "cats".into(),
        request,
        offset: 0,
        results: Ok(GifPage {
            gifs: vec![gif(id)],
            next_offset: None,
        }),
    };
    let ask = |app: &mut App| {
        app.apply(Action::SearchGifs("cats".into()), &egui::Context::default());
        app.window.gif_request
    };
    let found = |window: &Window| -> Vec<String> {
        window
            .gif_results
            .iter()
            .map(|gif| gif.id.clone())
            .collect()
    };
    let main = ask(&mut desk.app);
    let own = desk.app.in_window(WindowId::Chat(ann), ask).unwrap();
    assert_ne!(main, own);
    desk.send(page(own, "for Ann"));
    assert!(found(&desk.app.window).is_empty());
    assert_eq!(found(desk.window(ann)), ["for Ann"]);
    desk.send(page(main, "for Bob"));
    assert_eq!(found(&desk.app.window), ["for Bob"]);
    assert_eq!(found(desk.window(ann)), ["for Ann"]);

    // An answer that comes after its window is gone changes no other.
    let late = desk.app.in_window(WindowId::Chat(ann), ask).unwrap();
    desk.close(ann);
    assert!(desk.app.windows.chats.is_empty());
    desk.send(page(late, "too late"));
    assert_eq!(found(&desk.app.window), ["for Bob"]);
}

#[test]
fn a_window_stays_on_its_account() {
    let mut desk = Desk::new();
    let mut work = desk.add_account();
    desk.act(Action::SwitchAccount(second()));
    let own = desk.open_apart(ANN);
    desk.focus(None);
    desk.act(Action::SwitchAccount(first()));
    // The same person in the other account is another chat.
    desk.open(ANN);
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(ANN));
    assert_eq!(desk.app.account().id, first());
    assert_eq!(desk.shown(own).title, "Ann at work");

    let _ = (desk.sent(), drain(&mut work));
    desk.focus(Some(own));
    desk.write("from work");
    desk.press(Key::Enter, Modifiers::NONE);
    assert_eq!(texts_sent(&drain(&mut work)), [(ANN, "from work")]);
    assert!(texts_sent(&desk.sent()).is_empty());
    assert_eq!(desk.app.account().id, first());

    // It goes with its account, and nothing else does.
    desk.focus(None);
    desk.app.finish_removed(1);
    desk.settle();
    assert!(desk.app.windows.chats.is_empty());
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(ANN));
}

#[test]
fn closing_a_window_keeps_what_was_typed_in_it() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    desk.write("later");
    desk.close(ann);
    assert!(desk.app.windows.chats.is_empty());
    assert_eq!(desk.app.drafts.get(ANN).map(String::as_str), Some("later"));
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(BOB));
    desk.front.set(ViewportId::ROOT);
    desk.open(ANN);
    assert_eq!(desk.app.window.composer, "later");
}

#[test]
fn a_locked_app_shows_no_chat_in_any_window() {
    let mut desk = Desk::new();
    desk.app.settings.app_lock_hash = Some(crate::app_lock::verifier("open sesame"));
    let ann = desk.open_apart(ANN);
    desk.write("private");
    desk.app.lock_app();
    desk.settle();
    let shown = desk.shown(ann);
    assert_eq!(shown.title, "ZapFast");
    for text in &shown.texts {
        for hidden in ["Ann", "private"] {
            assert!(!text.contains(hidden), "{text:?} is behind the lock");
        }
    }
    assert!(shown.texts.iter().any(|text| text.contains("locked")));
    // Nothing new opens over it either.
    desk.app.actions.push(Action::OpenChatWindow(CY.into()));
    desk.settle();
    assert_eq!(desk.app.windows.chats.len(), 1);

    desk.app.app_lock.release();
    desk.settle();
    assert_eq!(desk.shown(ann).title, "Ann");
    assert_eq!(desk.window(ann).composer, "private");
}

#[test]
fn what_a_window_does_not_show_opens_in_the_main_one() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    let from_ann = |desk: &mut Desk, action: Action| {
        desk.app.windows.chat_mut(ann).unwrap().actions.push(action);
        desk.settle();
    };
    from_ann(&mut desk, Action::OpenChat(CY.into()));
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(CY));
    assert_eq!(desk.window(ann).open_chat.as_deref(), Some(ANN));
    from_ann(&mut desk, Action::ToggleSettings);
    assert_eq!(desk.app.window.page, Page::Settings);
    assert_eq!(desk.window(ann).page, Page::Chats);
    // A second press would close them for the one who asked to see them.
    from_ann(&mut desk, Action::ToggleSettings);
    assert_eq!(desk.app.window.page, Page::Settings);

    // A chat with a window of its own opens there, not in the main one.
    desk.focus(None);
    desk.open(BOB);
    let cy = desk.open_apart(CY);
    from_ann(
        &mut desk,
        Action::PrefillComposer {
            chat: CY.into(),
            text: "Hi Cy".into(),
        },
    );
    assert_eq!(desk.window(cy).composer, "Hi Cy");
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(BOB));
}

#[test]
fn an_action_follows_the_message_opened_in_another_window() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    desk.focus(None);
    // As the starred list's menu does.
    desk.app.actions.extend([
        Action::OpenMessage {
            chat: ANN.into(),
            message: "m1".into(),
        },
        Action::Reply("m1".into()),
    ]);
    desk.settle();
    assert_eq!(desk.window(ann).reply_to.as_deref(), Some("m1"));
    assert!(desk.app.window.reply_to.is_none());
    // Alone, it is about the main window's own chat.
    desk.act(Action::CancelReply);
    desk.act(Action::Reply("m1".into()));
    assert_eq!(desk.app.window.reply_to.as_deref(), Some("m1"));
}

#[test]
fn a_private_reply_starts_where_the_person_is_shown() {
    let mut desk = Desk::new();
    let group = desk.open_apart(GROUP);
    let reply = Action::ReplyPrivately {
        chat: GROUP.into(),
        message: "m1".into(),
    };
    let answered = |window: &Window| {
        window
            .reply_to
            .as_ref()
            .is_some_and(|quote| quote.chat.as_deref() == Some(GROUP))
    };
    let from_group = |desk: &mut Desk, action: Action| {
        desk.app
            .windows
            .chat_mut(group)
            .unwrap()
            .actions
            .push(action);
        desk.settle();
    };
    from_group(&mut desk, reply.clone());
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(ANN));
    assert!(answered(&desk.app.window));

    desk.focus(None);
    desk.open(BOB);
    let ann = desk.open_apart(ANN);
    from_group(&mut desk, reply);
    assert!(answered(desk.window(ann)));
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(BOB));
}

#[test]
fn the_keys_of_a_chats_window_are_about_that_window() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    // Lists and pages belong to the main window.
    desk.press(Key::ArrowDown, Modifiers::ALT);
    desk.press(Key::Num3, Modifiers::COMMAND);
    desk.press(Key::Escape, Modifiers::NONE);
    assert_eq!(desk.window(ann).open_chat.as_deref(), Some(ANN));
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(BOB));
    // Stepping through the list skips the chat shown apart.
    desk.focus(None);
    desk.press(Key::ArrowUp, Modifiers::ALT);
    assert_ne!(desk.app.window.open_chat.as_deref(), Some(BOB));
    assert_eq!(desk.window(ann).open_chat.as_deref(), Some(ANN));
    desk.press(Key::ArrowDown, Modifiers::ALT);
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(BOB));
    // Its place in the list still brings it forward.
    desk.app
        .windows
        .chat_mut(ann)
        .unwrap()
        .window
        .focus_composer = false;
    desk.press(Key::Num1, Modifiers::COMMAND);
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(BOB));

    desk.focus(Some(ann));
    desk.press(Key::W, Modifiers::COMMAND);
    assert!(desk.app.windows.chats.is_empty());
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(BOB));
}

#[test]
fn a_ctrl_click_opens_a_chat_apart() {
    let mut desk = Desk::new();
    let row = desk
        .ctx
        .data(|data| data.get_temp::<egui::Rect>(crate::ui::chats::chat_row_id(CY)))
        .expect("the chat's row");
    let button = |pressed| egui::Event::PointerButton {
        pos: row.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::COMMAND,
    };
    desk.frame_with(vec![
        egui::Event::ModifiersChanged(Modifiers::COMMAND),
        egui::Event::PointerMoved(row.center()),
    ]);
    desk.frame_with(vec![button(true)]);
    desk.frame_with(vec![button(false)]);
    desk.frame_with(vec![egui::Event::ModifiersChanged(Modifiers::NONE)]);
    desk.settle();
    assert!(desk.app.shown_apart(&first(), CY));
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(BOB));
}

#[test]
fn a_chat_that_goes_away_takes_its_window() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    let cy = desk.open_apart(CY);
    desk.write("half");
    // Locked on the phone, it is only for the locked folder.
    let mut locked = desk.app.chat(CY).unwrap().clone();
    locked.locked = true;
    desk.send(Event::ChatUpdated(Box::new(locked)));
    assert!(desk.app.windows.chat(cy).is_none());
    assert_eq!(desk.app.drafts.get(CY).map(String::as_str), Some("half"));
    assert!(!desk.app.can_have_window(CY));
    desk.act(Action::OpenChatWindow(CY.into()));
    assert_eq!(desk.app.windows.chats.len(), 1);

    desk.send(Event::ChatRemoved { chat: ANN.into() });
    assert!(desk.app.windows.chat(ann).is_none());
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(BOB));
}

#[test]
fn one_window_at_a_time_has_the_player() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    assert!(desk.app.owns_sound());
    desk.app.in_window(WindowId::Chat(ann), App::take_sound);
    assert!(!desk.app.owns_sound());
    desk.app.voice_clip_chat = Some(ANN.into());
    // What the main window does about sound leaves another's alone.
    desk.open(CY);
    assert_eq!(desk.app.voice_clip_chat.as_deref(), Some(ANN));
    desk.close(ann);
    assert!(desk.app.owns_sound(), "it comes back with the window gone");
    assert_eq!(desk.app.voice_clip_chat, None);
}

#[test]
fn a_window_in_place_gives_the_main_one_back() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    let cy = desk.open_apart(CY);
    desk.app.actions.push(Action::FocusComposer);
    let open = |app: &mut App| app.window.open_chat.clone();
    let seen = desk.app.in_window(WindowId::Chat(ann), |app| {
        let inner = app.in_window(WindowId::Chat(cy), open);
        let main = app.in_window(WindowId::Main, open);
        assert!(app.actions.is_empty(), "each window has its own queue");
        (open(app), inner, main)
    });
    let (own, inner, main) = seen.expect("the window is there");
    assert_eq!(own.as_deref(), Some(ANN));
    assert_eq!(inner.flatten().as_deref(), Some(CY));
    assert_eq!(main.flatten().as_deref(), Some(BOB));
    assert_eq!(desk.app.window.open_chat.as_deref(), Some(BOB));
    assert_eq!(desk.app.actions, [Action::FocusComposer]);
    assert_eq!(desk.app.in_window(WindowId::Chat(99), open), None);
}
