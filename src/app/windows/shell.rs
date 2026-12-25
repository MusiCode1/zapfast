//! Runs the extra windows. Each one is a second [`App`], drawn in an egui
//! viewport of its own. The account it shows stays in the main window's
//! list, where the roster, the tray and the events go on finding it, and is
//! lent to the window for the length of the window's frame.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::Instant;

use super::actions::{self, Ask, Route};
use super::events::{self, Gone, View};
use super::policy::{self, Decision, Held, Holder, Kind, Request, Window, WindowId};
use super::{labels, pictures, prefs};
use crate::account::Account;
use crate::app::{App, AttachmentId};
use crate::backend::Event;
use crate::model::{AccountId, Action, Chat, ChatId, Message};
use crate::paths::AppDirs;
use crate::settings::{AccountRoster, AccountSettings};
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
    // What goes to the window showing a chat, from wherever it was asked.
    static FORWARD: RefCell<Vec<(Holder, AccountId, Action)>> = const { RefCell::new(Vec::new()) };
    // Who last asked an account's worker for what its answer does not say.
    static ASKED: RefCell<Vec<(Holder, AccountId, Ask)>> = const { RefCell::new(Vec::new()) };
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
    if REQUESTS.with_borrow(|requests| !requests.is_empty())
        || FORWARD.with_borrow(|forward| !forward.is_empty())
    {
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
    REQUESTS.set(Vec::new());
    FORWARD.set(Vec::new());
    ASKED.set(Vec::new());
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

/// At the start of [`App::open_chat`]. True when another window has the
/// chat open, which opens it there and comes forward: two composers on one
/// chat would each keep a different draft.
pub(crate) fn elsewhere(app: &App, chat: &str) -> bool {
    let account = &app.account().id;
    let holder = HELD.with_borrow(|held| policy::holder(held, here(), account, chat));
    if let Some(holder) = holder {
        forward(holder, account.clone(), Action::OpenChat(chat.to_owned()));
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

/// At the start of [`App::apply`]. What goes to a place in a chat another
/// window shows goes there; what an extra window may not do itself goes to
/// the main window; `None` then.
pub(crate) fn redirect(app: &App, action: Action) -> Option<Action> {
    let me = here();
    let account = &app.account().id;
    if let Some(chat) = actions::goes_into(&action)
        && let Some(holder) = HELD.with_borrow(|held| policy::holder(held, me, account, chat))
    {
        forward(holder, account.clone(), action);
        return None;
    }
    if let Some(ask) = actions::asks(&action) {
        ASKED.with_borrow_mut(|asked| {
            asked.retain(|(_, of, what)| of != account || *what != ask);
            asked.push((me, account.clone(), ask));
        });
    }
    if CURRENT.get().is_none() {
        return Some(action);
    }
    match actions::route(&action) {
        Route::Here => Some(action),
        Route::Drop => None,
        route => {
            let account = account.clone();
            FOR_MAIN.with_borrow_mut(|queued| queued.push((account, action, route)));
            None
        }
    }
}

/// At the start of [`App::lock_app`]. True in an extra window, which leaves
/// the lock to the main window. In the main window, what records, plays or
/// films in every window stops as the lock comes down: a recording kept in
/// a window could come back with its draft.
pub(crate) fn locking(app: &mut App) -> bool {
    if CURRENT.get().is_some() {
        let account = app.account().id.clone();
        FOR_MAIN.with_borrow_mut(|queued| {
            queued.push((account, Action::LockApp, Route::Main { show: false }));
        });
        return true;
    }
    if app.settings.app_lock_hash.is_none() || app.app_lock.is_locked() {
        return false;
    }
    let mut windows = WINDOWS.take();
    for extra in &mut windows.open {
        extra.lend(app, silence);
    }
    WINDOWS.set(windows);
    false
}

/// The chat row menu's item. Not for a locked chat: its folder is open in
/// this window only, and a new window would not show it.
pub(crate) fn chat_menu(app: &App, menu: &mut fastframe_ui::MenuUi<'_>, chat: &Chat) {
    if chat.locked {
        return;
    }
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

fn forward(holder: Holder, account: AccountId, action: Action) {
    FORWARD.with_borrow_mut(|forward| forward.push((holder, account, action)));
}

/// The window the hooks run in.
fn here() -> Holder {
    CURRENT.get().map_or(Holder::Main, Holder::Window)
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

/// Whether a chat can open in a window of its own: it still exists, and is
/// not locked.
fn openable(main: &App, account: &AccountId, chat: &str) -> bool {
    main.accounts
        .iter()
        .find(|held| &held.id == account)
        .and_then(|held| held.chats.iter().find(|shown| shown.id == chat))
        .is_some_and(|shown| !shown.locked)
}

/// After a window had its account: what is remembered about the pictures
/// staged in it comes to it, and the rest goes to the main window. A draft
/// opened or left there took its pictures with it, and a picture still
/// being saved must not be sendable as it was before its edit.
fn settle_pictures(window: &mut App, main: &mut App) {
    let staged: Vec<AttachmentId> = window.pending.iter().map(|staged| staged.id).collect();
    pictures::settle(
        &mut window.picture_origins,
        &mut main.picture_origins,
        &staged,
    );
    pictures::settle(
        &mut window.picture_applying,
        &mut main.picture_applying,
        &staged,
    );
    pictures::settle(
        &mut window.picture_unsaved,
        &mut main.picture_unsaved,
        &staged,
    );
    drop_stale_editor(window);
}

/// Closes the picture editor, or the wait for it, on a picture no longer
/// staged here: its draft went with its chat, which was left, locked or
/// removed. What the editor had not kept is dropped, as cancelling it does.
fn drop_stale_editor(app: &mut App) {
    let staged: Vec<AttachmentId> = app.pending.iter().map(|staged| staged.id).collect();
    let gone = |id: &AttachmentId| !staged.contains(id);
    if app
        .picture_edit
        .as_ref()
        .is_some_and(|edit| gone(&edit.target))
    {
        app.picture_edit = None;
        app.picture_texture = None;
    }
    if app.picture_inspecting.as_ref().is_some_and(gone) {
        app.picture_inspecting = None;
    }
    if app.picture_reopen.as_ref().is_some_and(gone) {
        app.picture_reopen = None;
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
        let mut closing = Vec::new();
        let mut index = 0;
        // By index: each window sees what the ones before it changed.
        while index < self.open.len() {
            self.publish(main);
            let extra = &mut self.open[index];
            if !extra.show(main, ctx) {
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
        // The window showing the chat carries out what was asked for it,
        // and comes forward. Gone since, nothing carries it out.
        for (holder, account, action) in FORWARD.take() {
            match policy::decide(&Request::Focus(holder), &on_screen(main), &self.views()) {
                Decision::Focus(id) => {
                    if let Some(extra) = self.find(id)
                        && extra.account == account
                    {
                        extra.app.actions.push(action);
                        extra.focus = true;
                    }
                }
                Decision::FocusMain => {
                    if main.account().id == account {
                        main.actions.push(action);
                        ctx.request_repaint();
                    }
                    focus_main(ctx);
                }
                Decision::Open { .. } | Decision::Ignore => {}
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
        if let Some(ask) = events::answers(&event) {
            let asker = ASKED.with_borrow_mut(|asked| {
                let at = asked
                    .iter()
                    .position(|(_, of, what)| of == &account && *what == ask)?;
                Some(asked.remove(at).0)
            });
            let window = match asker {
                Some(Holder::Window(id)) => self.open.iter().position(|extra| extra.id == id),
                Some(Holder::Main) | None => None,
            };
            return match window {
                Some(index) => self.open[index].apply(main, event),
                None => Some(event),
            };
        }
        // Someone reading the chat in a window is not notified of it.
        let event = if self
            .open
            .iter()
            .any(|extra| extra.account == account && events::read_here(&extra.view(), &event))
        {
            events::unnoticed(event)
        } else {
            event
        };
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
        // Nor does a window open later on what is gone.
        REQUESTS.with_borrow_mut(|requests| {
            requests.retain(|request| match (request, gone) {
                (Request::Chat { account: of, chat }, Gone::Chat(removed)) => {
                    of != account || chat != removed
                }
                (Request::Chat { account: of, .. } | Request::Account(of), Gone::Account) => {
                    of != account
                }
                _ => true,
            });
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
        // A chat removed or locked since it was asked for stays where it
        // is: a window opened on it would show nothing.
        if let Some(chat) = &chat
            && !openable(main, &account, chat)
        {
            return;
        }
        // Made before the chat leaves where it is, so a window that cannot
        // be made takes nothing with it.
        let Some(mut extra) = self.make(main, kind, account) else {
            main.toast_error(labels::open_failed(main.locale));
            return;
        };
        if let Some(chat) = chat {
            // Its draft, and what is remembered about the pictures in it,
            // go back to the account, and come to the new window as it
            // opens the chat.
            match take_from {
                Some(Holder::Window(id)) => {
                    if let Some(from) = self.find(id) {
                        from.lend(main, App::close_open_chat);
                    }
                }
                Some(Holder::Main) => {
                    main.close_open_chat();
                    drop_stale_editor(main);
                }
                None => {}
            }
            self.publish(main);
            let opened = extra.lend(main, |app| {
                app.open_chat(chat.clone());
                app.open_chat.as_deref() == Some(chat.as_str())
            });
            if opened != Some(true) {
                // The window would not open it: it goes back where it was.
                match take_from {
                    Some(Holder::Window(id)) => {
                        if let Some(from) = self.find(id) {
                            from.lend(main, |app| app.open_chat(chat));
                        }
                    }
                    Some(Holder::Main) => main.open_chat(chat),
                    None => {}
                }
                extra.close(main);
                self.publish(main);
                return;
            }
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
        let mut settings = prefs::for_window(&main.settings, &main.settings);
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
        // What the window numbers (staged files, GIF searches, the info
        // panel's lists) is answered by number through the main window's
        // events, so it numbers far from the main window and from every
        // other window.
        let base = (id + 1) << 40;
        app.next_pending_id = base;
        app.gif_request = base;
        app.info_media_request = base;
        Some(Extra {
            id,
            kind,
            account,
            app: Box::new(app),
            open_chat: None,
            scroll_chat_into_view: None,
            search: String::new(),
            search_selected: None,
            search_hits: Vec::new(),
            search_due: None,
            data: egui::util::IdTypeMap::default(),
            focus: true,
            reading: false,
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
        ASKED.with_borrow_mut(|asked| {
            asked.retain(|(holder, ..)| !matches!(holder, Holder::Window(id) if ids.contains(id)));
        });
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
            Route::MainAs => {
                if main.account().id != account {
                    main.apply(Action::SwitchAccount(account.clone()), ctx);
                    drop_stale_editor(main);
                }
                // An account no longer there is not stood in for by another.
                if main.account().id == account {
                    main.apply(actions::for_main(action), ctx);
                    show = true;
                }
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
    /// The chat list's search, for the same reason: each window searches
    /// for its own words, and a code typed in one opens the locked chats
    /// there alone.
    search: String,
    search_selected: Option<ChatId>,
    search_hits: Vec<Message>,
    search_due: Option<Instant>,
    /// egui's memory of the window's widgets: their scroll, their text and
    /// its undo, their popups. egui keeps one for every viewport, and many
    /// of ZapFast's widgets have the same id in every window.
    data: egui::util::IdTypeMap,
    /// To be brought forward in its next frame.
    focus: bool,
    /// Someone read its chat in its last frame.
    reading: bool,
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
        settle_pictures(&mut self.app, main);
        Some(out)
    }

    fn swap_view(&mut self, index: usize) {
        let account = &mut self.app.accounts[index];
        std::mem::swap(&mut account.open_chat, &mut self.open_chat);
        std::mem::swap(
            &mut account.scroll_chat_into_view,
            &mut self.scroll_chat_into_view,
        );
        std::mem::swap(&mut account.search, &mut self.search);
        std::mem::swap(&mut account.search_selected, &mut self.search_selected);
        std::mem::swap(&mut account.search_hits, &mut self.search_hits);
        std::mem::swap(&mut account.search_due, &mut self.search_due);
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
            search: &self.search,
            reading: self.reading,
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
    fn show(&mut self, main: &mut App, ctx: &egui::Context) -> bool {
        let viewport = egui::ViewportId::from_hash_of(("zapfast-extra-window", self.id));
        let kind = self.kind;
        let focus = std::mem::take(&mut self.focus);
        let locale = main.locale;
        let given = main.settings.clone();
        let mut data = std::mem::take(&mut self.data);
        let mut seen = Seen::default();
        let mut changed = None;
        let open = self.lend(main, |app| {
            // A theme, a language or a zoom changed in the main window's
            // settings shows here too.
            let settings = prefs::for_window(&given, &app.settings);
            if app.settings != settings {
                app.settings = settings;
            }
            app.locale = locale;
            // A chat locked from the main window leaves this one, with what
            // it showed of it.
            if hide_locked(app) && kind == Kind::Chat {
                return false;
            }
            let before = app.settings.clone();
            let builder = builder(kind, &labels::title(&shows(app, kind)));
            let open = ctx.show_viewport_immediate(viewport, builder, |ui, _| {
                let ctx = ui.ctx().clone();
                if focus {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                let closing = ctx.input(|input| input.viewport().close_requested());
                ctx.data_mut(|memory| std::mem::swap(memory, &mut data));
                seen = draw(app, ui);
                ctx.data_mut(|memory| std::mem::swap(memory, &mut data));
                !closing
            });
            if app.settings != before {
                changed = Some(app.settings.clone());
            }
            open
        });
        self.data = data;
        self.reading = seen.reading;
        if seen.touched {
            // Someone at any window keeps the app lock away.
            main.app_lock.note_input();
        }
        // What the window changed in the settings is the app's, and saved.
        if let Some(changed) = changed {
            let settings = prefs::for_main(&main.settings, &changed);
            if settings != main.settings {
                main.settings = settings;
                main.mark_settings_dirty();
            }
        }
        open == Some(true) && !self.broken
    }

    /// Closes the window. Its draft goes back to its chat, as leaving the
    /// chat in the main window keeps one.
    fn close(mut self, main: &mut App) {
        self.lend(main, App::close_open_chat);
        // Whatever the window still remembers about pictures is about ones
        // parked with a draft now, which the main window opens next.
        pictures::settle(
            &mut self.app.picture_origins,
            &mut main.picture_origins,
            &[],
        );
        pictures::settle(
            &mut self.app.picture_applying,
            &mut main.picture_applying,
            &[],
        );
        pictures::settle(
            &mut self.app.picture_unsaved,
            &mut main.picture_unsaved,
            &[],
        );
        drop(self.app);
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            log::warn!("could not remove a closed window's folder: {error}");
        }
    }
}

/// What a window's frame saw.
#[derive(Default)]
struct Seen {
    /// Someone read the chat on screen: the window had the keyboard, on the
    /// conversation.
    reading: bool,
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
    let reading = focused && app.chat_view() && !app.launch_untouched && !app.window_hidden;
    Seen { reading, touched }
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
