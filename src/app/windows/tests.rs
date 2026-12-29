//! The main window and the chats' own, drawn headless in one process.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use egui::{Key, Modifiers};
use fastframe_shell::{Closed, Headless, Resident};
use tokio::sync::mpsc::UnboundedReceiver;

use super::*;
use crate::account::Account;
use crate::app::Conversation;
use crate::backend::{Backend, Command, LinkStatus};
use crate::calls::{CallPhase, CallUpdate};
use crate::model::{CallDirection, Chat, Content, Delivery, Gif, GifPage, Message};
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
    /// The pictures of the main window that were gone before it was painted.
    lost: Vec<egui::TextureId>,
}

/// What there is of the window eframe runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Main {
    Seen,
    /// Hidden where it is.
    Unseen,
    /// Closed, with ZapFast running on.
    Gone,
    /// Closed, and ZapFast ended.
    Ended,
}

/// The app with its windows on a desktop, where one of them has the focus.
/// It goes through eframe's and the shell's part of closing a window.
struct Desk {
    app: App,
    main: Main,
    /// Whether eframe's window was told to close, which it does in the next
    /// frame.
    told_to_close: bool,
    /// How many windows eframe made.
    made: usize,
    ctx: egui::Context,
    commands: UnboundedReceiver<Command>,
    events: std::sync::mpsc::Sender<Event>,
    front: Rc<Cell<ViewportId>>,
    /// What happens in each chat's window during the next frame.
    input: Rc<RefCell<HashMap<ViewportId, Vec<egui::Event>>>>,
    /// The windows the desktop asks to close.
    closed: Vec<ViewportId>,
    /// The size the desktop gives a chat's window.
    room: Rc<Cell<egui::Vec2>>,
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

fn pictures(shape: &egui::Shape, out: &mut Vec<egui::TextureId>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| pictures(shape, out)),
        shape => out.push(shape.texture_id()),
    }
}

fn raw_input(
    viewport: ViewportId,
    size: egui::Vec2,
    focused: bool,
    events: Vec<egui::Event>,
) -> egui::RawInput {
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
        let mut desk = Self {
            app,
            main: Main::Gone,
            told_to_close: false,
            made: 0,
            ctx: egui::Context::default(),
            commands,
            events,
            front: Rc::new(Cell::new(ViewportId::ROOT)),
            input: Rc::default(),
            closed: Vec::new(),
            room: Rc::new(Cell::new(SIZE)),
            shown: Rc::default(),
            directory,
        };
        desk.make_window();
        desk.open(BOB);
        desk
    }

    /// On a Wayland desktop.
    fn wayland() -> Self {
        let mut desk = Self::new();
        desk.app.wayland = true;
        desk
    }

    /// Makes eframe's window, which gets the focus.
    fn make_window(&mut self) {
        let chat = self.app.chat_in_next_window();
        self.shown.borrow_mut().clear();
        self.shown.borrow_mut().insert(
            ViewportId::ROOT,
            Shown {
                title: chat
                    .and_then(|chat| chat.title)
                    .unwrap_or_else(|| "ZapFast".to_owned()),
                ..Default::default()
            },
        );
        self.app.take_window_activation();
        self.ctx = egui::Context::default();
        self.app.attach(&self.ctx);
        self.made += 1;
        self.main = Main::Seen;
        self.told_to_close = false;
        self.front.set(ViewportId::ROOT);
        crate::shared::headless_windows(
            &self.ctx,
            {
                let (front, input) = (self.front.clone(), self.input.clone());
                let room = self.room.clone();
                move |viewport| {
                    let events = input.borrow_mut().remove(&viewport).unwrap_or_default();
                    raw_input(viewport, room.get(), front.get() == viewport, events)
                }
            },
            {
                let shown = self.shown.clone();
                move |viewport, builder, output| {
                    let mut drawn = Shown {
                        title: builder.title.clone().unwrap_or_default(),
                        ..Default::default()
                    };
                    for clipped in &output.shapes {
                        texts(&clipped.shape, &mut drawn.texts);
                    }
                    shown.borrow_mut().insert(viewport, drawn);
                }
            },
        );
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

    /// One frame of every window, with `events` in eframe's.
    fn frame_with(&mut self, events: Vec<egui::Event>) {
        match self.main {
            Main::Seen | Main::Unseen => {}
            Main::Gone => {
                match Resident::headless_frame(&mut self.app, &self.ctx) {
                    Headless::Show => self.make_window(),
                    Headless::Quit => self.main = Main::Ended,
                    _ => {}
                }
                return;
            }
            Main::Ended => return,
        }
        let front = self.front.get();
        let size = if self.app.main_in_root() {
            egui::vec2(1180.0, 780.0)
        } else {
            self.room.get()
        };
        let mut input = raw_input(ViewportId::ROOT, size, front == ViewportId::ROOT, events);
        for chat in &self.app.windows.chats {
            input.viewports.entry(chat.viewport()).or_default().focused =
                Some(front == chat.viewport());
        }
        if std::mem::take(&mut self.told_to_close) {
            self.closed.push(ViewportId::ROOT);
        }
        let mut closes = self.closed.contains(&ViewportId::ROOT);
        for closed in self.closed.drain(..) {
            let info = input.viewports.entry(closed).or_default();
            info.events.push(egui::ViewportEvent::Close);
        }
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| {
            app.background_frame(ui.ctx());
            app.window_logic(ui.ctx());
            app.frame_ui(ui);
        });
        output.textures_delta.clear();
        assert!(!self.app.in_chat_window(), "the main window is in place");
        let mut drawn = Shown::default();
        for clipped in &output.shapes {
            texts(&clipped.shape, &mut drawn.texts);
            pictures(&clipped.shape, &mut drawn.lost);
        }
        let textures = self.ctx.tex_manager();
        drawn
            .lost
            .retain(|picture| textures.read().meta(*picture).is_none());
        for command in &output.viewport_output[&ViewportId::ROOT].commands {
            match command {
                ViewportCommand::Close => self.told_to_close = true,
                ViewportCommand::CancelClose => closes = false,
                ViewportCommand::Visible(true) => self.main = Main::Seen,
                ViewportCommand::Visible(false) => self.main = Main::Unseen,
                ViewportCommand::Title(title) => drawn.title.clone_from(title),
                _ => {}
            }
        }
        let mut shown = self.shown.borrow_mut();
        let main = shown.entry(ViewportId::ROOT).or_default();
        if drawn.title.is_empty() {
            drawn.title = std::mem::take(&mut main.title);
        }
        *main = drawn;
        drop(shown);
        if closes {
            self.window_closes();
        }
    }

    /// What the shell does once eframe's window is closed.
    fn window_closes(&mut self) {
        match Resident::closed(&self.app) {
            Closed::Reopen => self.make_window(),
            Closed::Hide => {
                Resident::window_gone(&mut self.app);
                self.main = Main::Gone;
            }
            Closed::Quit => {
                self.app.shutdown();
                self.main = Main::Ended;
            }
        }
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
        self.closed.push(self.viewport(id));
        self.frame_with(Vec::new());
        self.settle();
    }

    /// Closes eframe's window, whichever is shown there.
    fn close_main(&mut self) {
        self.closed.push(ViewportId::ROOT);
        self.frame_with(Vec::new());
        self.settle();
    }

    /// Whether the main window is drawn, with `chat` open.
    fn main_shows(&self, chat: &str) -> bool {
        self.main == Main::Seen
            && self.app.main_in_root()
            && self.app.window.open_chat.as_deref() == Some(chat)
            && !self.shown.borrow()[&ViewportId::ROOT].texts.is_empty()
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
fn a_window_drawn_more_often_leaves_the_main_one_its_icons() {
    let mut desk = Desk::new();
    let ann = desk.open_apart(ANN);
    let ann = desk.viewport(ann);
    // As when its text grows by a line, which lays the window out twice.
    desk.ctx.on_end_pass(
        "fixture",
        std::sync::Arc::new(move |ui| {
            if ui.ctx().viewport_id() == ann {
                ui.ctx().request_discard("fixture");
            }
        }),
    );
    for _ in 0..20 {
        desk.settle();
        let shown = desk.shown.borrow();
        let lost = &shown[&ViewportId::ROOT].lost;
        assert!(lost.is_empty(), "{lost:?}");
    }
    let passes = |window| desk.ctx.cumulative_pass_nr_for(window);
    assert!(passes(ann) > passes(ViewportId::ROOT));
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

/// Two chats in windows of their own, the second in use, and a draft in the
/// main window.
fn two_chats(mut desk: Desk) -> (Desk, u64, u64) {
    desk.write("half");
    let ann = desk.open_apart(ANN);
    let cy = desk.open_apart(CY);
    desk.write("later");
    (desk, ann, cy)
}

fn drafts(commands: &[Command]) -> Vec<(&str, &str)> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::SaveDraft { chat, text } => Some((chat.as_str(), text.as_str())),
            _ => None,
        })
        .collect()
}

#[test]
fn the_main_window_hides_and_leaves_the_chats_open() {
    for tray in [false, true] {
        let (mut desk, ann, cy) = two_chats(Desk::new());
        desk.app.test_tray_shown = Some(tray);
        let windows = [desk.viewport(ann), desk.viewport(cy)];
        desk.sent();
        desk.close_main();
        assert_eq!(desk.main, Main::Unseen, "with a tray: {tray}");
        assert_eq!(drafts(&desk.sent()), [(BOB, "half")]);
        assert_eq!([desk.viewport(ann), desk.viewport(cy)], windows);
        desk.focus(Some(ann));
        desk.write("on we go");
        assert_eq!(desk.window(ann).composer, "on we go");
        assert_eq!(desk.window(cy).composer, "later");
        assert_eq!(desk.shown(cy).title, "Cy");
        // Nobody sees the chat that is open in the main one.
        let bob = desk.app.chat(BOB).unwrap().clone();
        desk.sent();
        desk.send(unread(&bob));
        assert!(reads(&desk.sent()).is_empty());

        desk.act(Action::ShowWindow);
        assert!(desk.main_shows(BOB));
        assert_eq!(desk.app.window.composer, "half");
        assert_eq!([desk.viewport(ann), desk.viewport(cy)], windows);
        assert_eq!(desk.made, 1, "it is the same window all along");
    }
}

#[test]
fn on_wayland_a_chat_takes_the_place_of_the_closed_main_window() {
    let (mut desk, ann, cy) = two_chats(Desk::wayland());
    let size = (
        desk.app.settings.window_width,
        desk.app.settings.window_height,
    );
    desk.sent();
    desk.close_main();
    assert_eq!((desk.main, desk.made), (Main::Seen, 2));
    assert_eq!(drafts(&desk.sent()), [(BOB, "half")]);
    // The one used last, as it was.
    assert_eq!(desk.viewport(cy), ViewportId::ROOT);
    assert_eq!(desk.shown(cy).title, "Cy");
    assert_eq!(desk.window(cy).composer, "later");
    assert_ne!(desk.viewport(ann), ViewportId::ROOT);
    assert_eq!(desk.shown(ann).title, "Ann");
    desk.write(", then");
    assert_eq!(desk.window(cy).composer, "later, then");
    // A message is read in it as in any window.
    let cys = desk.app.chat(CY).unwrap().clone();
    let bobs = desk.app.chat(BOB).unwrap().clone();
    desk.sent();
    desk.send(unread(&bobs));
    desk.send(unread(&cys));
    assert_eq!(reads(&desk.sent()), [CY]);

    // It closes: the other one is next, and the text stays.
    desk.close(cy);
    assert_eq!((desk.main, desk.made), (Main::Seen, 3));
    assert_eq!(
        desk.app.drafts.get(CY).map(String::as_str),
        Some("later, then")
    );
    assert_eq!(desk.viewport(ann), ViewportId::ROOT);
    assert_eq!(desk.shown(ann).title, "Ann");
    assert!(desk.app.windows.chats[0].focused);

    // The main window takes its place back.
    desk.act(Action::ShowWindow);
    assert!(desk.main_shows(BOB));
    assert_eq!(desk.app.window.composer, "half");
    assert_ne!(desk.viewport(ann), ViewportId::ROOT);
    assert_eq!(desk.shown(ann).title, "Ann");
    assert_eq!(
        (
            desk.app.settings.window_width,
            desk.app.settings.window_height
        ),
        size,
        "a chat's size is not the main window's"
    );
}

#[test]
fn a_chat_keeps_its_size_in_the_windows_made_again_for_it() {
    let mut desk = Desk::wayland();
    // A desktop that draws the title bar inside the size it was asked for.
    desk.room.set(SIZE - egui::vec2(0.0, 35.0));
    let ann = desk.open_apart(ANN);
    let asked = |desk: &Desk| desk.app.windows.chat(ann).unwrap().size;
    assert_eq!(asked(&desk), SIZE);
    // In the main window's place, and in its own again.
    desk.close_main();
    assert_eq!(asked(&desk), SIZE);
    desk.act(Action::ShowWindow);
    assert_eq!(asked(&desk), SIZE);

    // The reader makes it smaller, once it stands.
    let chat = desk.app.windows.chat_mut(ann).unwrap();
    chat.made = Instant::now().checked_sub(SIZE_SETTLES);
    desk.settle();
    assert_eq!(asked(&desk), SIZE);
    let smaller = egui::vec2(400.0, 500.0);
    desk.room.set(smaller);
    desk.settle();
    assert_eq!(asked(&desk), smaller);
    desk.close_main();
    assert_eq!(asked(&desk), smaller);
}

#[test]
fn the_last_window_to_close_decides_as_the_main_one_does() {
    for make in [Desk::new, Desk::wayland] {
        for tray in [false, true] {
            let (mut desk, ann, cy) = two_chats(make());
            desk.app.test_tray_shown = Some(tray);
            desk.close_main();
            desk.close(ann);
            assert!(matches!(desk.main, Main::Seen | Main::Unseen));
            desk.close(cy);
            assert_eq!(desk.app.drafts.get(CY).map(String::as_str), Some("later"));
            if tray {
                assert_eq!(desk.main, Main::Gone);
                desk.act(Action::ShowWindow);
                assert!(desk.main_shows(BOB), "the tray brings the main one back");
            } else {
                assert_eq!(desk.main, Main::Ended);
            }
        }
    }
}

#[test]
fn a_chat_that_goes_away_does_not_end_zapfast() {
    for make in [Desk::new, Desk::wayland] {
        let mut desk = make();
        desk.app.test_tray_shown = Some(false);
        desk.open_apart(ANN);
        desk.close_main();
        desk.send(Event::ChatRemoved { chat: ANN.into() });
        assert!(desk.app.windows.chats.is_empty());
        assert!(desk.main_shows(BOB));
    }
}

#[test]
fn quitting_keeps_what_was_typed_in_every_window() {
    for make in [Desk::new, Desk::wayland] {
        for closed in [false, true] {
            let (mut desk, ..) = two_chats(make());
            if closed {
                desk.close_main();
            }
            desk.sent();
            desk.act(Action::Quit);
            assert_eq!(desk.main, Main::Ended);
            let sent = desk.sent();
            for draft in [(BOB, "half"), (CY, "later")] {
                assert!(drafts(&sent).contains(&draft), "{draft:?} in {sent:?}");
            }
        }
    }
}

/// On Wayland only a new window gets the focus, and the click's token is for
/// that one alone.
#[test]
fn a_notification_brings_its_chats_window_forward() {
    let click = |desk: &mut Desk, chat: &str| {
        desk.app
            .notification_opens
            .lock()
            .unwrap()
            .push(crate::notify::Click {
                target: crate::notify::NotificationTarget {
                    account: first(),
                    chat: chat.into(),
                    message: Some("m1".into()),
                },
                activation: Some(crate::notify::ActivationToken::new("click".into())),
            });
        desk.settle();
        assert_eq!(desk.app.take_window_activation(), None, "used or dropped");
    };
    let (mut desk, ann, cy) = two_chats(Desk::wayland());
    let (anns, cys) = (desk.viewport(ann), desk.viewport(cy));
    click(&mut desk, ANN);
    assert_ne!(desk.viewport(ann), anns, "a window that is new");
    assert_eq!((desk.viewport(cy), desk.made), (cys, 1), "alone");

    // In the main one's place it cannot be made again alone: it asks.
    desk.close_main();
    let place = [ann, cy].map(|id| desk.viewport(id) == ViewportId::ROOT);
    assert_eq!(place, [false, true]);
    click(&mut desk, CY);
    assert_eq!(desk.made, 2);
    // By itself it is.
    desk.close(ann);
    click(&mut desk, CY);
    assert_eq!((desk.viewport(cy), desk.made), (ViewportId::ROOT, 3));

    let (mut desk, ann, _) = two_chats(Desk::new());
    let anns = desk.viewport(ann);
    click(&mut desk, ANN);
    assert_eq!((desk.viewport(ann), desk.made), (anns, 1));
}

/// Hidden, the main window no longer shows that the microphone is on. With a
/// tray the call goes on, as it does without any window.
#[test]
fn a_call_ends_with_the_main_window_unless_zapfast_stays() {
    for (tray, phase, ends) in [
        (false, CallPhase::Active, true),
        (true, CallPhase::Active, false),
        // It rings on the desktop too, and the main window comes for it.
        (false, CallPhase::Incoming, false),
    ] {
        let mut desk = Desk::new();
        desk.app.test_tray_shown = Some(tray);
        desk.open_apart(ANN);
        desk.app.handle_call_update(CallUpdate {
            generation: 1,
            chat: BOB.to_owned(),
            direction: CallDirection::Incoming,
            video: false,
            phase,
            started: (phase == CallPhase::Active).then(Instant::now),
            muted: false,
            camera_on: false,
            speaker_muted: false,
            remote_video: false,
            video_requested: false,
            outcome: None,
            peer_audio: None,
            lost_devices: Vec::new(),
            microphone: None,
            speaker: None,
            camera: None,
            group: None,
        });
        desk.sent();
        desk.close_main();
        let hung_up = desk
            .sent()
            .iter()
            .any(|command| matches!(command, Command::HangupCall));
        assert_eq!(hung_up, ends, "{phase:?} with a tray: {tray}");
        assert_eq!(desk.main, Main::Unseen);
    }
}

/// A new window has no scroll position of its own.
#[test]
fn a_window_made_again_is_at_the_same_message() {
    let mut desk = Desk::wayland();
    for chat in [BOB, ANN] {
        let messages = (0..300)
            .map(|index| {
                let mut row = message(chat, &format!("{index}"), &format!("Line {index}"));
                row.timestamp -= 300 - index;
                // Rows of every height, which only drawing them tells.
                row.content = Content::text("word ".repeat(1 + index as usize % 90));
                row
            })
            .collect();
        desk.app.conversations.get_mut(chat).unwrap().messages = messages;
    }
    let ann = desk.open_apart(ANN);
    let anns = &mut desk.app.windows.chat_mut(ann).unwrap().window;
    for (window, message) in [(anns, "200"), (&mut desk.app.window, "120")] {
        window.scroll_anchor = Some(message.into());
        window.scroll_to_bottom = false;
    }
    desk.settle();
    let places = |desk: &Desk| {
        [&desk.app.window, desk.window(ann)].map(|window| {
            let place = window.reading_place.clone().expect("not at the end");
            (place.message, place.top)
        })
    };
    let before = places(&desk);
    for (made, step) in [(2, None), (3, Some(Action::ShowWindow))] {
        match step {
            None => desk.close_main(),
            Some(action) => desk.act(action),
        }
        assert_eq!(desk.made, made);
        let after = places(&desk);
        for (before, after) in before.iter().zip(&after) {
            assert_eq!(before.0, after.0, "window {made}");
            assert!((before.1 - after.1).abs() < 1.0, "{before:?} {after:?}");
        }
    }
    // At the end it stays at the end.
    desk.act(Action::ScrollToBottom);
    assert_eq!(desk.app.window.reading_place, None);
    desk.close_main();
    desk.act(Action::ShowWindow);
    assert!(desk.app.window.at_bottom);
}
