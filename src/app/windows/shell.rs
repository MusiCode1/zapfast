//! Runs the extra windows. Each one is a second [`App`], drawn in an egui
//! viewport of its own. The account it shows stays in the main window's
//! list, where the roster, the tray and the events go on finding it, and is
//! lent to the window for the length of the window's frame.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use super::actions::{self, Route};
use super::events::{self, Gone, View};
use super::policy::{self, Decision, Held, Holder, Kind, Request, Window, WindowId};
use super::receipts::{self, Watch};
use super::textures::Textures;
use super::{labels, pictures, prefs, presence};
use crate::account::Account;
use crate::app::{App, AttachmentId};
use crate::backend::{Command, Event};
use crate::model::{AccountId, Action, Chat, ChatId, Message, Page, PollDraft};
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
}

/// After the main window's frame: opens what the menus asked for, closes
/// what no longer belongs, and draws every extra window.
pub fn ui(main: &mut App, ui: &egui::Ui) {
    let ctx = ui.ctx().clone();
    let mut windows = WINDOWS.take();
    let passed_on = windows.frame(main, &ctx);
    windows.textures.sweep();
    WINDOWS.set(windows);
    // With the windows back in place, so the hooks this runs see them.
    hand_on(main, passed_on, &ctx);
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
    // No window keeps an account online any longer.
    windows.tell_presence(main);
    WINDOWS.set(windows);
    HELD.set(Vec::new());
    REQUESTS.set(Vec::new());
    FORWARD.set(Vec::new());
}

/// At every pass of the app, drawn or not, after the main window's own
/// work: a window no one is in front of any longer stops keeping its
/// account online, though it may not be drawn again for a while.
pub fn logic(main: &mut App, ctx: &egui::Context) {
    let mut windows = WINDOWS.take();
    windows.textures.install(ctx);
    // What the main window just told its worker in its own work, before
    // anything in this pass turns it to another account.
    windows.hear_main(main);
    windows.away(main, ctx);
    WINDOWS.set(windows);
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
pub(crate) fn redirect(app: &mut App, action: Action) -> Option<Action> {
    let account = app.account().id.clone();
    if let Some(chat) = actions::goes_into(&action)
        && let Some(holder) = HELD.with_borrow(|held| policy::holder(held, here(), &account, chat))
    {
        forward(holder, account, action);
        return None;
    }
    if CURRENT.get().is_none() {
        return Some(action);
    }
    match actions::route(&action) {
        Route::Here => Some(action),
        Route::Drop => None,
        Route::MainOnly => {
            app.toast(labels::main_only(app.locale));
            None
        }
        route => {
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

fn find_chat<'a>(main: &'a App, account: &AccountId, chat: &str) -> Option<&'a Chat> {
    main.accounts
        .iter()
        .find(|held| &held.id == account)
        .and_then(|held| held.chats.iter().find(|shown| shown.id == chat))
}

/// Whether a chat can open in a window of its own: it still exists, and is
/// not locked.
fn openable(main: &App, account: &AccountId, chat: &str) -> bool {
    find_chat(main, account, chat).is_some_and(|shown| !shown.locked)
}

/// Whether what was passed on to another window may still be carried out
/// there: the chat it opens, or goes into, still exists.
fn still_there(main: &App, account: &AccountId, action: &Action) -> bool {
    actions::chat_of(action).is_none_or(|chat| find_chat(main, account, chat).is_some())
}

/// Takes from the chat list's search what the window may no longer show:
/// the hits in chats that went, or that were locked while their folder is
/// shut here.
fn drop_hidden_hits(app: &mut App) {
    let folder_open = app.locked_folder_open();
    let account: &mut Account = app;
    let Account {
        chats, search_hits, ..
    } = account;
    if search_hits.is_empty() {
        return;
    }
    let shown: HashSet<&str> = chats
        .iter()
        .filter(|chat| !chat.locked || folder_open)
        .map(|chat| chat.id.as_str())
        .collect();
    search_hits.retain(|hit| shown.contains(hit.chat.as_str()));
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
    /// What each account's worker was told about someone looking at it.
    presence: HashMap<AccountId, presence::Told>,
    /// What each account's worker follows the receipts of, as far as it
    /// was told.
    receipts: HashMap<AccountId, Option<Watch>>,
    /// The main window's account and the receipts it followed there, as
    /// last seen, and when it opened them.
    main_watch: Option<(AccountId, Option<Watch>)>,
    main_since: u64,
    /// Counts what windows opened, to tell which one opened last.
    clock: u64,
    /// The windows were drawn since the app's last pass.
    drawn: bool,
    /// What the main window and these draw their icons from.
    textures: Textures,
}

impl Windows {
    /// What was passed on to the chat the main window shows comes back, to
    /// be carried out once the windows are in place again.
    fn frame(&mut self, main: &mut App, ctx: &egui::Context) -> Vec<(AccountId, Action)> {
        if main.app_lock.is_locked() {
            // Locking discards every recording; one in a window must not
            // come back with its draft as the window closes.
            for extra in &mut self.open {
                extra.lend(main, silence);
            }
        }
        self.drawn = true;
        let passed_on = self.serve(main, ctx);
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
        self.follow_receipts(main);
        self.tell_presence(main);
        passed_on
    }

    /// What the main window told its account's worker since it was last
    /// seen is what that worker follows.
    fn hear_main(&mut self, main: &App) {
        let seen = (main.account().id.clone(), main.receipts_watch.clone());
        if let Some((account, watch)) = receipts::main_told(self.main_watch.as_ref(), &seen) {
            if watch.is_some() {
                self.clock += 1;
                self.main_since = self.clock;
            }
            self.receipts.insert(account, watch);
        }
        self.main_watch = Some(seen);
    }

    /// The worker follows one group message's receipts for each account:
    /// the one whose info was opened last in any of its windows, then the
    /// one before.
    fn follow_receipts(&mut self, main: &mut App) {
        self.hear_main(main);
        let start = self.clock;
        for extra in &mut self.open {
            if extra.watch_seen != extra.app.receipts_watch {
                extra.watch_seen.clone_from(&extra.app.receipts_watch);
                self.clock += 1;
                extra.watch_since = self.clock;
            }
        }
        let main_account = main.account().id.clone();
        let main_wanted = main
            .receipts_watch
            .clone()
            .map(|watch| (self.main_since, watch));
        for account in &mut main.accounts {
            let mut wanted: Vec<(u64, Watch)> = self
                .open
                .iter()
                .filter(|extra| extra.account == account.id)
                .filter_map(|extra| Some((extra.watch_since, extra.app.receipts_watch.clone()?)))
                .collect();
            if account.id == main_account {
                wanted.extend(main_wanted.clone());
            }
            let newest = receipts::newest(&wanted);
            // Opened in a window in this frame: the main window asks for
            // its own itself.
            let fresh = newest.is_some_and(|(since, _)| *since > start);
            let newest = newest.map(|(_, watch)| watch.clone());
            let heard = self.receipts.entry(account.id.clone()).or_default();
            if let Some(watch) = receipts::tell(heard, newest, fresh) {
                account.backend.send(Command::WatchReceipts(watch));
            }
        }
        self.receipts
            .retain(|id, _| main.accounts.iter().any(|account| &account.id == id));
    }

    /// Between the windows' frames: one no longer in front of anyone, or
    /// no longer drawn at all, is not there for its account's presence.
    fn away(&mut self, main: &mut App, ctx: &egui::Context) {
        let drawn = std::mem::take(&mut self.drawn);
        ctx.input(|input| {
            for extra in &mut self.open {
                let unfocused = input
                    .raw
                    .viewports
                    .get(&extra.viewport())
                    .is_some_and(|info| info.focused == Some(false));
                if !drawn || unfocused {
                    extra.present = false;
                }
            }
        });
        self.tell_presence(main);
    }

    /// Tells each account's worker that someone is looking at it while a
    /// window showing it has the keyboard, though the main window does not.
    fn tell_presence(&mut self, main: &mut App) {
        let display_off = main.power.conditions().display_off;
        for account in &mut main.accounts {
            let window = !display_off
                && self
                    .open
                    .iter()
                    .any(|extra| extra.account == account.id && extra.present);
            let told = self.presence.entry(account.id.clone()).or_default();
            if let Some(online) = presence::tell(told, account.reported_online, window) {
                account.backend.send(Command::SetOnline(online));
            }
        }
        self.presence
            .retain(|id, _| main.accounts.iter().any(|account| &account.id == id));
    }

    /// Opens, and brings forward, what was asked for. What was passed on to
    /// the chat the main window shows is returned.
    fn serve(&mut self, main: &mut App, ctx: &egui::Context) -> Vec<(AccountId, Action)> {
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
        // and comes forward. Gone since, nothing carries it out, and nothing
        // comes forward.
        let mut passed_on = Vec::new();
        for (holder, account, action) in FORWARD.take() {
            match policy::decide(&Request::Focus(holder), &on_screen(main), &self.views()) {
                Decision::Focus(id) => {
                    let there = still_there(main, &account, &action);
                    if let Some(extra) = self.find(id)
                        && extra.account == account
                        && there
                    {
                        extra.app.actions.push(action);
                        extra.focus = true;
                    }
                }
                Decision::FocusMain => passed_on.push((account, action)),
                Decision::Open { .. } | Decision::Ignore => {}
            }
        }
        passed_on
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
        if events::files_a_call(&event) {
            self.refresh_calls(main, &account, target);
        }
        match target {
            Some(index) => self.open[index].apply(main, event),
            None => Some(event),
        }
    }

    /// A call filed in a chat's history: the Calls page reads its list again,
    /// once, whichever windows show it. Who applies the event reads it on
    /// their own page, as the main window always has.
    fn refresh_calls(&self, main: &mut App, account: &AccountId, target: Option<usize>) {
        let main_shows = !main.events_hidden && main.page == Page::Calls;
        let window_shows = self
            .open
            .iter()
            .any(|extra| &extra.account == account && extra.app.page == Page::Calls);
        let applier_reads = match target {
            Some(index) => self.open[index].app.page == Page::Calls,
            None => main_shows,
        };
        if (main_shows || window_shows) && !applier_reads {
            main.backend.send(Command::LoadCallLog);
        }
    }

    /// Takes a removed chat, or every chat of an unlinked account, from the
    /// windows, with their composers: nothing of it is saved again as they
    /// close. A window kept for one chat closes with it. A window of the
    /// account that does not show the chat drops what it showed about it: a
    /// confirmation, its search hits, its info panel.
    fn forget(&mut self, main: &mut App, account: &AccountId, gone: &Gone) {
        let mut closing = Vec::new();
        for extra in &mut self.open {
            if &extra.account != account {
                continue;
            }
            match gone {
                Gone::Chat(chat) => {
                    if extra.own.open_chat.as_ref() != Some(chat) {
                        extra.lend(main, |app| app.leave_chat(chat));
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
        // Nor is what was passed on carried out on what is gone.
        FORWARD.with_borrow_mut(|forward| {
            forward.retain(|(_, of, action)| match gone {
                Gone::Chat(removed) => {
                    of != account || actions::chat_of(action) != Some(removed.as_str())
                }
                Gone::Account => of != account,
            });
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
                chat: extra.own.open_chat.clone()?,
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
                chat: extra.own.open_chat.clone(),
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
        // What the window numbers (staged files, GIF searches, searches in
        // the chat, the info panel's lists) is answered by number through
        // the main window's events, so it numbers far from the main window
        // and from every other window.
        let base = (id + 1) << 40;
        app.next_pending_id = base;
        app.gif_request = base;
        app.chat_search_request = base;
        app.info_media_request = base;
        Some(Extra {
            id,
            kind,
            account,
            app: Box::new(app),
            own: Own::default(),
            data: egui::util::IdTypeMap::default(),
            focus: true,
            present: false,
            watch_seen: None,
            watch_since: 0,
            asked_export: None,
            asked_contact: None,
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

/// Carries out in the main window what was passed on to the chat it shows:
/// while it still shows that account, and the chat is still there.
fn hand_on(main: &mut App, passed_on: Vec<(AccountId, Action)>, ctx: &egui::Context) {
    for (account, action) in passed_on {
        if main.account().id == account && still_there(main, &account, &action) {
            main.apply(action, ctx);
            focus_main(ctx);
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
            Route::Here | Route::Drop | Route::MainOnly => {}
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

/// What a window keeps of its own on the account. It lives on the account,
/// so it goes in with it for the window's frame and comes out with it, and
/// the main window keeps its own.
#[derive(Default)]
struct Own {
    /// The chat the window shows and the scroll it asked for.
    open_chat: Option<ChatId>,
    scroll_chat_into_view: Option<ChatId>,
    /// The chat list's search: each window searches for its own words, and
    /// a code typed in one opens the locked chats there alone.
    search: String,
    search_selected: Option<ChatId>,
    search_hits: Vec<Message>,
    search_due: Option<Instant>,
    /// What its dialogs are writing, and what they wait for: a group made or
    /// a location sent from one window must be what was written there, for
    /// the chat shown there. A poll is made in the main window only; the
    /// window keeps its own empty draft, so that what it does to its own
    /// leaves the main window's alone.
    new_group: Option<crate::new_group::Draft>,
    new_group_request: Option<u64>,
    poll_draft: PollDraft,
    poll_creating: bool,
    location_draft: String,
}

impl Own {
    fn swap(&mut self, account: &mut Account) {
        std::mem::swap(&mut account.open_chat, &mut self.open_chat);
        std::mem::swap(
            &mut account.scroll_chat_into_view,
            &mut self.scroll_chat_into_view,
        );
        std::mem::swap(&mut account.search, &mut self.search);
        std::mem::swap(&mut account.search_selected, &mut self.search_selected);
        std::mem::swap(&mut account.search_hits, &mut self.search_hits);
        std::mem::swap(&mut account.search_due, &mut self.search_due);
        std::mem::swap(&mut account.new_group, &mut self.new_group);
        std::mem::swap(&mut account.new_group_request, &mut self.new_group_request);
        std::mem::swap(&mut account.poll_draft, &mut self.poll_draft);
        std::mem::swap(&mut account.poll_creating, &mut self.poll_creating);
        std::mem::swap(&mut account.location_draft, &mut self.location_draft);
    }
}

struct Extra {
    id: WindowId,
    kind: Kind,
    account: AccountId,
    /// Holds a stand-in account while the window has none lent.
    app: Box<App>,
    own: Own,
    /// egui's memory of the window's widgets: their scroll, their text and
    /// its undo, their popups. egui keeps one for every viewport, and many
    /// of ZapFast's widgets have the same id in every window.
    data: egui::util::IdTypeMap,
    /// To be brought forward in its next frame.
    focus: bool,
    /// Someone was in front of it in its last frame: it had the keyboard.
    present: bool,
    /// The receipts it showed, as last seen, and when it opened them.
    watch_seen: Option<Watch>,
    watch_since: u64,
    /// The last chat export, and number lookup for a new contact, asked for
    /// here: the account runs one of each at a time, from any window, and
    /// the answer goes to the window that asked.
    asked_export: Option<u64>,
    asked_contact: Option<u64>,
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
        self.own.swap(&mut self.app.accounts[0]);
        let outer = CURRENT.replace(Some(self.id));
        let out = run(&mut self.app);
        CURRENT.set(outer);
        self.give_back(main, at);
        main.accounts[at].settings.last_chat = last_chat;
        settle_pictures(&mut self.app, main);
        Some(out)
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
        self.own.swap(&mut self.app.accounts[here]);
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
            open: self.own.open_chat.as_deref(),
            search: &self.own.search,
            new_group_request: self.own.new_group_request,
            asked_export: self.asked_export,
            asked_contact: self.asked_contact,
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

    fn viewport(&self) -> egui::ViewportId {
        egui::ViewportId::from_hash_of(("zapfast-extra-window", self.id))
    }

    /// Draws the window. False when it is to close.
    fn show(&mut self, main: &mut App, ctx: &egui::Context) -> bool {
        let viewport = self.viewport();
        let kind = self.kind;
        let focus = std::mem::take(&mut self.focus);
        let locale = main.locale;
        let given = main.settings.clone();
        let mut data = std::mem::take(&mut self.data);
        let mut seen = Seen::default();
        let mut changed = None;
        let mut asked = (None, None);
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
            // Nor is anything of a chat that went, or was locked, drawn in
            // this frame: an editor on its picture, a search hit in it.
            drop_stale_editor(app);
            drop_hidden_hits(app);
            let before = app.settings.clone();
            let requests = |app: &App| {
                (
                    app.chat_export.as_ref().map(|(request, _)| *request),
                    app.new_contact_request,
                )
            };
            let requested = requests(&*app);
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
            let now = requests(&*app);
            asked = (
                now.0.filter(|_| now.0 != requested.0),
                now.1.filter(|_| now.1 != requested.1),
            );
            open
        });
        self.asked_export = asked.0.or(self.asked_export);
        self.asked_contact = asked.1.or(self.asked_contact);
        self.data = data;
        self.present = seen.present;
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
        // The receipts it followed go back to those opened before, in the
        // windows' next frame.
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
    /// Someone was in front of the window: it had the keyboard.
    present: bool,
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
    // Presence is told for every window at once, after them all. The
    // window's frame reports what the window would say, so it says what is
    // recorded already and the record does not flip between the two.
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
    // Which receipts the worker follows is chosen for every window of the
    // account at once, after them all: the window only says what it shows.
    let wanted = receipts::wanted(app.dialog.as_ref());
    if wanted != app.receipts_watch {
        app.message_receipts = None;
        app.receipts_watch = wanted;
    }
    Seen {
        present: focused && !app.window_hidden,
        touched,
    }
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

#[cfg(test)]
mod tests;
