//! Runs the extra windows. Each one is a second [`App`], drawn in an egui
//! viewport of its own. The account it shows stays in the main window's
//! list, where the roster, the tray and the events go on finding it, and is
//! lent to the window for the length of the window's frame.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use super::actions::{self, Route};
use super::events::{self, Gone, View};
use super::labels;
use super::policy::{self, Decision, Held, Holder, Kind, Request, Window, WindowId};
use crate::account::Account;
use crate::app::{App, AttachmentId};
use crate::backend::Event;
use crate::model::{AccountId, Action, Chat, ChatId};
use crate::paths::AppDirs;
use crate::settings::{AccountRoster, AccountSettings, Settings};
use crate::theme::Icon;

thread_local! {
    // Here rather than in a field of `App` or of the binary's shell, so this
    // edition adds no field to a struct of upstream's. eframe draws on one
    // thread.
    static WINDOWS: RefCell<Windows> = RefCell::default();
    // Menus drawn in an extra window ask while `WINDOWS` is taken out to
    // draw it, so requests wait apart.
    static REQUESTS: RefCell<Vec<Request>> = const { RefCell::new(Vec::new()) };
    // The window whose account is lent out right now: the hooks in `App`
    // learn from it which window they run in. None in the main window.
    static CURRENT: Cell<Option<WindowId>> = const { Cell::new(None) };
    // Every chat on screen, for the hooks to look up while `WINDOWS` is
    // taken out.
    static HELD: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
    // What an extra window did that the main window carries out.
    static FOR_MAIN: RefCell<Vec<(AccountId, Action, Route)>> = const { RefCell::new(Vec::new()) };
}

/// After the main window's frame: opens what the menus asked for, closes
/// what no longer belongs, and draws every extra window.
pub fn ui(main: &mut App, ui: &egui::Ui) {
    let ctx = ui.ctx().clone();
    let mut windows = WINDOWS.take();
    windows.frame(main, &ctx);
    WINDOWS.set(windows);
    // With the windows back in place, so the hooks this runs see them.
    hand_to_main(main, &ctx);
    // Asked for from an extra window, while it was drawn.
    if REQUESTS.with_borrow(|requests| !requests.is_empty()) {
        ctx.request_repaint();
    }
}

/// Before the app saves on quitting: each window's draft goes back to its
/// chat.
pub fn close_all(main: &mut App) {
    let mut windows = WINDOWS.take();
    for extra in std::mem::take(&mut windows.open) {
        extra.close(main);
    }
    WINDOWS.set(windows);
    HELD.set(Vec::new());
}

/// At the start of [`App::apply_backend_event`]. An event that answers what
/// an extra window asked for is applied there; `None` then, and the main
/// window applies nothing. An event that takes a chat or the account away
/// takes it from the windows first.
pub(crate) fn claim(main: &mut App, event: Event) -> Option<Event> {
    if CURRENT.get().is_some() || WINDOWS.with_borrow(|windows| windows.open.is_empty()) {
        return Some(event);
    }
    let mut windows = WINDOWS.take();
    let event = windows.claim(main, event);
    WINDOWS.set(windows);
    event
}

/// At the start of [`App::open_chat`]. True, and the window showing the
/// chat comes forward, when another window has it open: two composers on
/// one chat would each keep a different draft.
pub(crate) fn elsewhere(app: &App, chat: &str) -> bool {
    let me = CURRENT.get().map_or(Holder::Main, Holder::Window);
    let account = &app.account().id;
    let holder = HELD.with_borrow(|held| policy::holder(held, me, account, chat));
    if let Some(holder) = holder {
        ask(Request::Focus(holder));
    }
    holder.is_some()
}

/// At the start of [`App::restore_composer`], as the main window turns to
/// an account. A window showing that whole account closes first, so its
/// draft is back among the account's before the main window reads them, and
/// a chat another window shows stays there.
pub(crate) fn restoring(main: &mut App) {
    if CURRENT.get().is_some() || WINDOWS.with_borrow(|windows| windows.open.is_empty()) {
        return;
    }
    let account = main.account().id.clone();
    let mut windows = WINDOWS.take();
    let whole: Vec<WindowId> = windows
        .open
        .iter()
        .filter(|extra| extra.kind == Kind::Account && extra.account == account)
        .map(|extra| extra.id)
        .collect();
    windows.close(main, &whole);
    windows.publish(main);
    WINDOWS.set(windows);
    if let Some(open) = main.open_chat.clone()
        && HELD.with_borrow(|held| policy::holder(held, Holder::Main, &account, &open).is_some())
    {
        main.open_chat = None;
    }
}

/// At the start of [`App::apply`]. What an extra window may not do itself
/// goes to the main window; `None` then.
pub(crate) fn redirect(app: &App, action: Action) -> Option<Action> {
    if CURRENT.get().is_none() {
        return Some(action);
    }
    match actions::route(&action) {
        Route::Here => Some(action),
        Route::Drop => None,
        route => {
            let account = app.account().id.clone();
            FOR_MAIN.with_borrow_mut(|queued| queued.push((account, action, route)));
            None
        }
    }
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

/// The settings a window runs with: the main window's, without the update
/// check, which it alone makes. The lock's password stays, so the window
/// offers the lock's shortcut, which locks the main window and with it
/// every window; the window's own lock never locks (see `draw`).
fn window_settings(main: &App) -> Settings {
    let mut settings = main.settings.clone();
    settings.check_for_updates = false;
    settings
}

/// The attachments parked with a chat's draft.
fn parked(main: &App, account: &AccountId, chat: &str) -> Vec<AttachmentId> {
    main.accounts
        .iter()
        .find(|held| &held.id == account)
        .and_then(|held| held.attachment_drafts.get(chat))
        .map(|draft| draft.pending.iter().map(|staged| staged.id).collect())
        .unwrap_or_default()
}

/// Moves what one window remembers about pictures to another, with the
/// draft they are staged in. A picture still being saved must not be
/// sendable as it was before the edit in the window it moved to.
fn hand_over(from: &mut App, to: &mut App, ids: &[AttachmentId]) {
    for id in ids {
        if let Some(origin) = from.picture_origins.remove(id) {
            to.picture_origins.insert(*id, origin);
        }
        if let Some(origin) = from.picture_applying.remove(id) {
            to.picture_applying.insert(*id, origin);
        }
        if let Some(origin) = from.picture_unsaved.remove(id) {
            to.picture_unsaved.insert(*id, origin);
        }
        // Not reopened where the picture goes: the editor opening by itself
        // in another window would surprise more than it helps.
        if from.picture_reopen == Some(*id) {
            from.picture_reopen = None;
        }
    }
}

#[derive(Default)]
struct Windows {
    open: Vec<Extra>,
    next: WindowId,
}

impl Windows {
    fn frame(&mut self, main: &mut App, ctx: &egui::Context) {
        if main.app_lock.is_locked() {
            // Locking discards every recording; one in a window must not
            // come back with its draft as the window closes.
            for extra in &mut self.open {
                extra.lend(main, silence);
            }
        }
        self.serve(main, ctx);
        let stale = policy::stale(&on_screen(main), &self.views());
        self.close(main, &stale);
        let settings = window_settings(main);
        let mut closing = Vec::new();
        let mut index = 0;
        // By index: each window sees what the ones before it changed.
        while index < self.open.len() {
            self.publish(main);
            let extra = &mut self.open[index];
            if !extra.show(main, ctx, &settings) {
                closing.push(extra.id);
            }
            index += 1;
        }
        self.close(main, &closing);
        self.publish(main);
    }

    /// Opens, and brings forward, what was asked for.
    fn serve(&mut self, main: &mut App, ctx: &egui::Context) {
        for request in REQUESTS.take() {
            match policy::decide(&request, &on_screen(main), &self.views()) {
                Decision::Open {
                    kind,
                    account,
                    chat,
                    take_from,
                } => self.open(main, kind, account, chat, take_from),
                Decision::Focus(id) => {
                    if let Some(extra) = self.find(id) {
                        extra.focus = true;
                    }
                }
                Decision::FocusMain => focus_main(ctx),
                Decision::Ignore => {}
            }
        }
    }

    fn claim(&mut self, main: &mut App, event: Event) -> Option<Event> {
        // The event's account: the main window makes it the active one while
        // it applies that account's events.
        let account = main.account().id.clone();
        if let Some(gone) = events::gone(&event) {
            self.forget(main, &account, &gone);
        }
        for extra in &mut self.open {
            if extra.account == account
                && events::shares(&extra.view(), &event)
                && let Some(copy) = events::copy(&event)
            {
                extra.apply(main, copy);
            }
        }
        let target = self
            .open
            .iter()
            .position(|extra| extra.account == account && events::wants(&extra.view(), &event));
        match target {
            Some(index) => self.open[index].apply(main, event),
            None => Some(event),
        }
    }

    /// Takes a removed chat, or every chat of an unlinked account, from the
    /// windows, with their composers: nothing of it is saved again as they
    /// close. A window kept for one chat closes with it.
    fn forget(&mut self, main: &mut App, account: &AccountId, gone: &Gone) {
        let mut closing = Vec::new();
        for extra in &mut self.open {
            if &extra.account != account {
                continue;
            }
            match gone {
                Gone::Chat(chat) => {
                    if extra.open_chat.as_ref() != Some(chat) {
                        continue;
                    }
                    extra.lend(main, |app| app.forget_chat(chat));
                    if extra.kind == Kind::Chat {
                        closing.push(extra.id);
                    }
                }
                Gone::Account => {
                    extra.lend(main, |app| {
                        if let Some(open) = app.open_chat.clone() {
                            app.leave_chat(&open);
                        }
                    });
                    closing.push(extra.id);
                }
            }
        }
        self.close(main, &closing);
        HELD.with_borrow_mut(|held| {
            held.retain(|held| !matches!(held.holder, Holder::Window(id) if closing.contains(&id)));
        });
    }

    /// Every chat on screen, for the hooks. Called between windows, when no
    /// account is lent out.
    fn publish(&self, main: &App) {
        let mut held: Vec<Held> = main
            .accounts
            .get(main.active)
            .and_then(|account| {
                Some(Held {
                    holder: Holder::Main,
                    account: account.id.clone(),
                    chat: account.open_chat.clone()?,
                })
            })
            .into_iter()
            .collect();
        held.extend(self.open.iter().filter_map(|extra| {
            Some(Held {
                holder: Holder::Window(extra.id),
                account: extra.account.clone(),
                chat: extra.open_chat.clone()?,
            })
        }));
        HELD.set(held);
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

    fn open(
        &mut self,
        main: &mut App,
        kind: Kind,
        account: AccountId,
        chat: Option<ChatId>,
        take_from: Option<Holder>,
    ) {
        // Made before the chat leaves where it is, so a window that cannot
        // be made takes nothing with it.
        let Some(mut extra) = self.make(main, kind, account) else {
            main.toast_error(labels::open_failed(main.locale));
            return;
        };
        if let Some(chat) = chat {
            // What is remembered about the pictures in the chat's draft is
            // where the draft was last open: in the window it is taken
            // from, or else in the main window.
            match take_from {
                Some(Holder::Window(id)) => {
                    if let Some(from) = self.find(id) {
                        from.lend(main, App::close_open_chat);
                        let ids = parked(main, &from.account, &chat);
                        hand_over(&mut from.app, &mut extra.app, &ids);
                    }
                }
                Some(Holder::Main) | None => {
                    if take_from == Some(Holder::Main) {
                        main.close_open_chat();
                    }
                    let ids = parked(main, &extra.account, &chat);
                    hand_over(main, &mut extra.app, &ids);
                }
            }
            self.publish(main);
            extra.lend(main, |app| app.open_chat(chat));
        }
        self.open.push(extra);
        self.publish(main);
    }

    fn make(&mut self, main: &App, kind: Kind, account: AccountId) -> Option<Extra> {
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
        // Without a password, so the window does not start locked: its first
        // frame gives it the main window's.
        let mut settings = window_settings(main);
        settings.app_lock_hash = None;
        // The account the window holds while none is lent to it.
        let stand_in = [&dirs.config, &dirs.state, &dirs.cache, &dirs.runtime]
            .into_iter()
            .try_for_each(std::fs::create_dir_all)
            .and_then(|()| {
                Account::detached(
                    &dirs,
                    AccountId::first(),
                    AccountSettings::from_legacy(&settings),
                )
            });
        let stand_in = match stand_in {
            Ok((account, _)) => account,
            Err(error) => {
                log::warn!("could not make the folders of a new window: {error}");
                let _ = std::fs::remove_dir_all(&dir);
                return None;
            }
        };
        let roster = AccountRoster {
            active: stand_in.id.0.clone(),
            ..AccountRoster::default()
        };
        let mut app = App::with_accounts(
            dirs,
            settings,
            roster,
            vec![stand_in],
            0,
            main.waker.clone(),
        );
        // What the window numbers (staged files, GIF searches) is answered
        // by number through the main window's events, so it numbers far
        // from the main window and from every other window.
        let base = (id + 1) << 40;
        app.next_pending_id = base;
        app.gif_request = base;
        Some(Extra {
            id,
            kind,
            account,
            app: Box::new(app),
            open_chat: None,
            scroll_chat_into_view: None,
            data: egui::util::IdTypeMap::default(),
            focus: true,
            focused: false,
            broken: false,
            dir,
        })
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

/// Carries out what the extra windows left to the main window.
fn hand_to_main(main: &mut App, ctx: &egui::Context) {
    let mut show = false;
    for (account, action, route) in FOR_MAIN.take() {
        match route {
            Route::Main { show: forward } => {
                main.apply(action, ctx);
                show |= forward;
            }
            Route::MainForAccount { show: forward } => {
                // Applied with that account active, at the main window's
                // next frame.
                main.deferred_account_actions.push((account, action));
                ctx.request_repaint();
                show |= forward;
            }
            Route::Here | Route::Drop => {}
        }
    }
    if show {
        focus_main(ctx);
    }
}

fn focus_main(ctx: &egui::Context) {
    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
}

/// What locking takes from a window: what it records, plays and films.
fn silence(app: &mut App) {
    app.recording = None;
    app.camera = None;
    app.player.stop();
    app.video.stop();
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
    /// egui's memory of the window's widgets: their scroll, their text and
    /// its undo, their popups. egui keeps one for every viewport, and many
    /// of ZapFast's widgets have the same id in every window.
    data: egui::util::IdTypeMap,
    /// To be brought forward in its next frame.
    focus: bool,
    /// Had the keyboard in its last frame.
    focused: bool,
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
        // The chat a launch reopens is the main window's to choose.
        let last_chat = main.accounts[at].settings.last_chat.clone();
        std::mem::swap(&mut main.accounts[at], &mut self.app.accounts[0]);
        self.swap_view(0);
        let outer = CURRENT.replace(Some(self.id));
        let out = run(&mut self.app);
        CURRENT.set(outer);
        self.give_back(main, at);
        main.accounts[at].settings.last_chat = last_chat;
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

    /// The window as an event sees it.
    fn view(&self) -> View<'_> {
        View {
            app: &self.app,
            account: &self.account,
            open: self.open_chat.as_deref(),
            focused: self.focused,
        }
    }

    /// Applies an event in the window. Gives it back if the window cannot
    /// take it.
    fn apply(&mut self, main: &mut App, event: Event) -> Option<Event> {
        let mut event = Some(event);
        self.lend(main, |app| {
            if let Some(event) = event.take() {
                app.apply_backend_event(event, true);
            }
        });
        event
    }

    /// Draws the window. False when it is to close.
    fn show(&mut self, main: &mut App, ctx: &egui::Context, settings: &Settings) -> bool {
        let viewport = egui::ViewportId::from_hash_of(("zapfast-extra-window", self.id));
        let kind = self.kind;
        let focus = std::mem::take(&mut self.focus);
        let locale = main.locale;
        let mut data = std::mem::take(&mut self.data);
        let mut seen = Seen::default();
        let open = self.lend(main, |app| {
            // A theme, a language or a zoom changed in the main window's
            // settings shows here too.
            if &app.settings != settings {
                app.settings = settings.clone();
            }
            app.locale = locale;
            // A chat locked from the main window leaves this one, with what
            // it showed of it.
            if hide_locked(app) && kind == Kind::Chat {
                return false;
            }
            let builder = builder(kind, &labels::title(&shows(app, kind)));
            ctx.show_viewport_immediate(viewport, builder, |ui, _| {
                let ctx = ui.ctx().clone();
                if focus {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                let closing = ctx.input(|input| input.viewport().close_requested());
                ctx.data_mut(|memory| std::mem::swap(memory, &mut data));
                seen = draw(app, ui);
                ctx.data_mut(|memory| std::mem::swap(memory, &mut data));
                !closing
            })
        });
        self.data = data;
        self.focused = seen.focused;
        if seen.touched {
            // Someone at any window keeps the app lock away.
            main.app_lock.note_input();
        }
        open == Some(true) && !self.broken
    }

    /// Closes the window. Its draft goes back to its chat, as leaving the
    /// chat in the main window keeps one.
    fn close(mut self, main: &mut App) {
        self.lend(main, App::close_open_chat);
        // Whatever the window still remembers about pictures is about ones
        // parked with a draft now, which the main window opens next.
        let ids: Vec<AttachmentId> = self
            .app
            .picture_origins
            .keys()
            .chain(self.app.picture_applying.keys())
            .chain(self.app.picture_unsaved.keys())
            .copied()
            .collect();
        hand_over(&mut self.app, main, &ids);
        drop(self.app);
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            log::warn!("could not remove a closed window's folder: {error}");
        }
    }
}

/// What a window's frame saw.
#[derive(Default)]
struct Seen {
    focused: bool,
    /// Someone used the window.
    touched: bool,
}

/// One frame of an extra window, as the main window's shell runs one.
fn draw(app: &mut App, ui: &mut egui::Ui) -> Seen {
    let ctx = ui.ctx().clone();
    let focused =
        ctx.input(|input| input.viewport().focused.unwrap_or(true)) && !app.app_lock.is_locked();
    // Recording, or listening back, is using ZapFast too.
    let touched = ctx.input(|input| input.events.iter().any(crate::app::is_user_input))
        || app
            .recording
            .as_ref()
            .is_some_and(|recorder| !recorder.is_paused() || recorder.is_playing_back());
    // The main window keeps the time for every window and locks them all.
    app.app_lock.note_input();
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
        && app
            .chat(&open)
            .is_some_and(|chat| chat.unread > 0 && (!chat.locked || app.locked_folder_open()))
    {
        app.mark_read(&open);
    }
    app.accounts[0].reported_online = recorded;
    Seen { focused, touched }
}

/// Takes the open chat away when it is locked and its folder is shut, as
/// the main window does. True when it did.
fn hide_locked(app: &mut App) -> bool {
    let Some(open) = app.open_chat.clone() else {
        return false;
    };
    if app.chat(&open).is_some_and(|chat| chat.locked) && !app.locked_folder_open() {
        app.hide_locked_chat(&open);
        return true;
    }
    false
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
