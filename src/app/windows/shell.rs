//! Runs the extra windows. Each one is a second [`App`], drawn in an egui
//! viewport of its own. The account it shows stays in the main window's
//! list, where the roster, the tray and the events go on finding it, and is
//! lent to the window for the length of the window's frame.

use std::cell::RefCell;
use std::path::PathBuf;

use super::labels;
use super::policy::{self, Decision, Holder, Kind, Request, Window, WindowId};
use crate::app::App;
use crate::model::{AccountId, Chat, ChatId};
use crate::paths::AppDirs;
use crate::theme::Icon;

/// The text fields whose ids are the same in every window. egui keeps a
/// field's cursor and undo history by id, so each window keeps its own: an
/// undo in one window must not bring back what was typed in another.
const TEXT_FIELDS: [&str; 6] = [
    "composer-text",
    "chat-search",
    "search",
    "gif-search",
    "new-chat-search",
    "chat-message-search",
];

type TextState = egui::text_edit::TextEditState;

thread_local! {
    // Here rather than in a field of `App` or of the binary's shell, so this
    // edition adds no field to a struct of upstream's. eframe draws on one
    // thread.
    static WINDOWS: RefCell<Windows> = RefCell::default();
    // Menus drawn in an extra window ask while `WINDOWS` is taken out to
    // draw it, so requests wait apart.
    static REQUESTS: RefCell<Vec<Request>> = const { RefCell::new(Vec::new()) };
}

/// Before the main window's frame. The extra windows are drawn in its `ui`,
/// which eframe skips while it is minimized or covered, so while there are
/// any, `ui` runs anyway.
pub fn logic(ctx: &egui::Context) {
    let busy = WINDOWS.with_borrow(|windows| !windows.open.is_empty())
        || REQUESTS.with_borrow(|requests| !requests.is_empty());
    if busy {
        ctx.send_viewport_cmd_to(
            egui::ViewportId::ROOT,
            egui::ViewportCommand::RequestPaintWhileHidden,
        );
    }
}

/// After the main window's frame: opens what the menus asked for, closes
/// what no longer belongs, and draws every extra window.
pub fn ui(main: &mut App, ui: &egui::Ui) {
    let ctx = ui.ctx().clone();
    let mut windows = WINDOWS.take();
    windows.frame(main, &ctx);
    WINDOWS.set(windows);
}

/// Before the app saves on quitting: each window's draft goes back to its
/// chat.
pub fn close_all(main: &mut App) {
    let mut windows = WINDOWS.take();
    for extra in std::mem::take(&mut windows.open) {
        extra.close(main);
    }
    WINDOWS.set(windows);
}

/// The chat row menu's item.
pub(crate) fn chat_menu(app: &App, menu: &mut fastframe_ui::MenuUi<'_>, chat: &Chat) {
    if crate::ui::menu::item(
        menu,
        Some(Icon::ExternalLink),
        labels::open_chat(app.locale),
    ) {
        ask(Request::Chat {
            account: app.account().id.clone(),
            chat: chat.id.clone(),
        });
    }
}

/// The account switcher's items: one for each account the window does not
/// show.
pub(crate) fn account_menu(app: &App, ui: &mut egui::Ui) {
    if app.accounts.len() < 2 {
        return;
    }
    for (index, account) in app.accounts.iter().enumerate() {
        if index == app.active {
            continue;
        }
        let label = labels::open_account(app.locale, &account.display_label(app.locale));
        if crate::ui::widgets::menu_item(ui, &app.palette, Some(Icon::ExternalLink), &label) {
            ask(Request::Account(account.id.clone()));
            ui.close();
        }
    }
}

fn ask(request: Request) {
    REQUESTS.with_borrow_mut(|requests| requests.push(request));
}

/// What the main window shows, for [`policy`].
fn on_screen(main: &App) -> policy::Main {
    policy::Main {
        accounts: main
            .accounts
            .iter()
            .map(|account| account.id.clone())
            .collect(),
        active: main
            .accounts
            .get(main.active)
            .map(|account| account.id.clone()),
        open_chat: main
            .accounts
            .get(main.active)
            .and_then(|account| account.open_chat.clone()),
        away: main.app_lock.is_locked() || main.window_hidden,
    }
}

#[derive(Default)]
struct Windows {
    open: Vec<Extra>,
    next: WindowId,
}

impl Windows {
    fn frame(&mut self, main: &mut App, ctx: &egui::Context) {
        for request in REQUESTS.take() {
            match policy::decide(&request, &on_screen(main), &self.views()) {
                Decision::Open {
                    kind,
                    account,
                    chat,
                    take_from,
                } => {
                    match take_from {
                        Some(Holder::Main) => main.close_open_chat(),
                        Some(Holder::Window(id)) => {
                            if let Some(extra) = self.find(id) {
                                extra.lend(main, App::close_open_chat);
                            }
                        }
                        None => {}
                    }
                    self.open(main, kind, account, chat);
                }
                Decision::Focus(id) => {
                    if let Some(extra) = self.find(id) {
                        extra.focus = true;
                    }
                }
                Decision::Ignore => {}
            }
        }
        let stale = policy::stale(&on_screen(main), &self.views());
        self.close(main, &stale);
        let mut closing = Vec::new();
        for extra in &mut self.open {
            if !extra.show(main, ctx) {
                closing.push(extra.id);
            }
        }
        self.close(main, &closing);
        // Asked for from an extra window, while it was drawn.
        if REQUESTS.with_borrow(|requests| !requests.is_empty()) {
            ctx.request_repaint();
        }
    }

    fn views(&self) -> Vec<Window> {
        self.open
            .iter()
            .map(|extra| Window {
                id: extra.id,
                kind: extra.kind,
                account: extra.account.clone(),
                chat: extra.open_chat.clone(),
            })
            .collect()
    }

    fn find(&mut self, id: WindowId) -> Option<&mut Extra> {
        self.open.iter_mut().find(|extra| extra.id == id)
    }

    fn open(&mut self, main: &mut App, kind: Kind, account: AccountId, chat: Option<ChatId>) {
        let root = main.dirs.cache.join("extra-windows");
        if self.next == 0 {
            // What a run that ended without closing its windows left.
            let _ = std::fs::remove_dir_all(&root);
        }
        let id = self.next;
        self.next += 1;
        // The window's own settings and roster go here, never over the main
        // window's: it reads them from no file, and what it writes is lost
        // with it.
        let dir = root.join(id.to_string());
        let dirs = AppDirs {
            config: dir.join("config"),
            state: dir.join("state"),
            cache: dir.join("cache"),
            runtime: dir.join("runtime"),
        };
        if let Err(error) = [&dirs.config, &dirs.state, &dirs.cache, &dirs.runtime]
            .into_iter()
            .try_for_each(std::fs::create_dir_all)
        {
            log::warn!("could not make the folders of a new window: {error}");
            return;
        }
        let mut settings = main.settings.clone();
        // The main window's lock covers every window, and it alone looks for
        // updates.
        settings.app_lock_hash = None;
        settings.check_for_updates = false;
        let (app, _) = App::headless_waking(dirs, settings, main.waker.clone());
        let mut extra = Extra {
            id,
            kind,
            account,
            app: Box::new(app),
            open_chat: None,
            scroll_chat_into_view: None,
            text: vec![None; TEXT_FIELDS.len()],
            focus: true,
            broken: false,
            dir,
        };
        if let Some(chat) = chat {
            extra.lend(main, |app| app.open_chat(chat));
        }
        self.open.push(extra);
    }

    fn close(&mut self, main: &mut App, ids: &[WindowId]) {
        if ids.is_empty() {
            return;
        }
        let (closing, kept): (Vec<Extra>, Vec<Extra>) = std::mem::take(&mut self.open)
            .into_iter()
            .partition(|extra| ids.contains(&extra.id));
        self.open = kept;
        for extra in closing {
            extra.close(main);
        }
    }
}

struct Extra {
    id: WindowId,
    kind: Kind,
    account: AccountId,
    /// Holds a stand-in account while the window has none lent.
    app: Box<App>,
    /// The chat the window shows and the scroll it asked for. They live on
    /// the account, so they go in with it for the window's frame and come
    /// out with it, and the main window keeps its own.
    open_chat: Option<ChatId>,
    scroll_chat_into_view: Option<ChatId>,
    text: Vec<Option<TextState>>,
    focus: bool,
    /// The window ended up holding other accounts than the one lent, from an
    /// account linked in it: it closes.
    broken: bool,
    dir: PathBuf,
}

impl Extra {
    /// Runs `run` with the account lent to the window. `None`, running
    /// nothing, once the main window no longer has it.
    fn lend<R>(&mut self, main: &mut App, run: impl FnOnce(&mut App) -> R) -> Option<R> {
        let at = main
            .accounts
            .iter()
            .position(|account| account.id == self.account)?;
        std::mem::swap(&mut main.accounts[at], &mut self.app.accounts[0]);
        self.swap_view(0);
        let out = run(&mut self.app);
        self.give_back(main, at);
        Some(out)
    }

    fn swap_view(&mut self, index: usize) {
        let account = &mut self.app.accounts[index];
        std::mem::swap(&mut account.open_chat, &mut self.open_chat);
        std::mem::swap(
            &mut account.scroll_chat_into_view,
            &mut self.scroll_chat_into_view,
        );
    }

    /// Puts the account back where it was in the main window's list.
    fn give_back(&mut self, main: &mut App, at: usize) {
        let Some(here) = self
            .app
            .accounts
            .iter()
            .position(|account| account.id == self.account)
        else {
            // A removal finishes in the main window's events, so a window
            // cannot lose its account; the main window keeps the stand-in
            // rather than a gap if one ever did.
            log::error!("an extra window lost the account it was lent");
            self.broken = true;
            return;
        };
        self.swap_view(here);
        std::mem::swap(&mut main.accounts[at], &mut self.app.accounts[here]);
        if here != 0 || self.app.accounts.len() != 1 {
            self.app.accounts.swap(0, here);
            self.app.accounts.truncate(1);
            self.app.active = 0;
            self.broken = true;
        }
    }

    /// Draws the window. False when it is to close.
    fn show(&mut self, main: &mut App, ctx: &egui::Context) -> bool {
        let viewport = egui::ViewportId::from_hash_of(("zapfast-extra-window", self.id));
        let kind = self.kind;
        let focus = std::mem::take(&mut self.focus);
        let mut text = std::mem::take(&mut self.text);
        let open = self.lend(main, |app| {
            let builder = builder(kind, &labels::title(&shows(app, kind)));
            ctx.show_viewport_immediate(viewport, builder, |ui, _| {
                let ctx = ui.ctx().clone();
                if focus {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                let closing = ctx.input(|input| input.viewport().close_requested());
                swap_text(&ctx, &mut text);
                draw(app, ui);
                swap_text(&ctx, &mut text);
                !closing
            })
        });
        self.text = text;
        open == Some(true) && !self.broken
    }

    /// Closes the window. Its draft goes back to its chat, as leaving the
    /// chat in the main window keeps one.
    fn close(mut self, main: &mut App) {
        self.lend(main, App::close_open_chat);
        drop(self.app);
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            log::warn!("could not remove a closed window's folder: {error}");
        }
    }
}

/// One frame of an extra window, as the main window's shell runs one.
fn draw(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let focused =
        ctx.input(|input| input.viewport().focused.unwrap_or(true)) && !app.app_lock.is_locked();
    // Presence is the main window's to tell. The window's frame reports
    // what the window would say, so it says what is recorded already and
    // the record does not flip between the two each frame.
    let recorded = app.accounts[0].reported_online;
    app.accounts[0].reported_online = Some(focused && !app.window_hidden);
    app.tick(&ctx);
    app.tick_audio(&ctx);
    app.tick_video(&ctx);
    app.frame_ui(ui);
    // What comes into the chat on screen is read, as in the main window.
    if focused
        && app.chat_view()
        && !app.launch_untouched
        && let Some(open) = app.open_chat.clone()
        && app.chat(&open).is_some_and(|chat| chat.unread > 0)
    {
        app.mark_read(&open);
    }
    app.accounts[0].reported_online = recorded;
}

/// What the window's title names: its chat, or its account.
fn shows(app: &App, kind: Kind) -> String {
    let chat = match kind {
        Kind::Chat => app.open_chat.as_deref().and_then(|id| app.chat(id)),
        Kind::Account => None,
    };
    match chat {
        Some(chat) => app.chat_title(chat),
        None => app.account().display_label(app.locale),
    }
}

fn builder(kind: Kind, title: &str) -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title(title)
        .with_app_id(fastframe_desktop::desktop_entry("zapfast"))
        .with_inner_size(policy::size(kind))
        .with_min_inner_size([360.0, 300.0])
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false)
        // As the main window: no frame when ZapFast draws its own title bar.
        .with_decorations(!fastframe_titlebar::enabled())
}

/// Puts the window's text field state in egui's memory, keeping what was
/// there in its place. Called again, it puts everything back.
fn swap_text(ctx: &egui::Context, kept: &mut [Option<TextState>]) {
    for (&name, slot) in TEXT_FIELDS.iter().zip(kept) {
        let id = egui::Id::unique(name);
        let there = egui::TextEdit::load_state(ctx, id);
        match slot.take() {
            Some(state) => egui::TextEdit::store_state(ctx, id, state),
            None => ctx.data_mut(|data| data.remove::<TextState>(id)),
        }
        *slot = there;
    }
}
