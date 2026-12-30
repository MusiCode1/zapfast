//! The main window and an extra one, drawn headless the way eframe draws
//! them: the extra one inside the main window's frame.

use std::sync::Arc;

use egui::{TextureId, ViewportId};

use super::*;
use crate::app::Conversation;
use crate::backend::LinkStatus;
use crate::model::{Content, Delivery};
use crate::settings::Settings;

const ANN: &str = "15550001111@s.whatsapp.net";
const BOB: &str = "15550002222@s.whatsapp.net";

struct Desk {
    app: App,
    ctx: egui::Context,
    _directory: tempfile::TempDir,
}

fn message(chat: &str) -> Message {
    Message {
        id: "m1".into(),
        chat: chat.into(),
        sender: chat.into(),
        sender_name: None,
        from_me: false,
        timestamp: crate::util::now(),
        history_order: None,
        content: Content::text("Hello"),
        status: Delivery::None,
        delivered_at: None,
        read_at: None,
        quoted: None,
        reactions: Vec::new(),
        edited: false,
        mentions: Vec::new(),
        forwarded: false,
        thumbnail: None,
    }
}

fn input(viewport: ViewportId, size: [f32; 2]) -> egui::RawInput {
    let mut input = egui::RawInput {
        viewport_id: viewport,
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
        ..Default::default()
    };
    input.viewports.entry(viewport).or_default().focused = Some(viewport == ViewportId::ROOT);
    input
}

fn pictures(shape: &egui::Shape, out: &mut Vec<TextureId>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| pictures(shape, out)),
        shape => out.push(shape.texture_id()),
    }
}

impl Desk {
    /// Two chats, one of them open in the main window.
    fn new() -> Self {
        // A test before this one on the same thread may have left its own.
        WINDOWS.set(Windows::default());
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::headless(AppDirs::under(directory.path()), Settings::default()).0;
        let account = &mut app.accounts[0];
        account.link = LinkStatus::Connected;
        for (id, name) in [(ANN, "Ann"), (BOB, "Bob")] {
            let mut chat = Chat::new(id.into(), name.into());
            chat.last_activity = crate::util::now();
            account.chats.push(chat);
            account.conversations.insert(
                id.into(),
                Conversation {
                    messages: vec![message(id)],
                    complete: true,
                    requested: true,
                    ..Default::default()
                },
            );
        }
        app.actions.push(Action::OpenChat(BOB.into()));
        let mut desk = Self {
            app,
            ctx: egui::Context::default(),
            _directory: directory,
        };
        desk.make_window();
        desk
    }

    /// Makes the main window, as at the start and each time it comes back
    /// from the tray: with an egui context of its own.
    fn make_window(&mut self) {
        self.ctx = egui::Context::default();
        self.app.attach(&self.ctx);
        self.ctx.set_embed_viewports(false);
        egui::Context::set_immediate_viewport_renderer(|ctx, mut window| {
            let input = input(window.ids.this, policy::size(Kind::Chat));
            let mut output = ctx.run_ui(input, |ui| (window.viewport_ui_cb)(ui));
            output.textures_delta.clear();
        });
        for _ in 0..3 {
            self.frame();
        }
    }

    /// One frame of every window, in the order of the binary's shell. The
    /// pictures of the main window that are gone before it is painted.
    fn frame(&mut self) -> Vec<TextureId> {
        let app = &mut self.app;
        let input = input(ViewportId::ROOT, [1180.0, 780.0]);
        let mut output = self.ctx.run_ui(input, |ui| {
            app.background_frame(ui.ctx());
            super::logic(app, ui.ctx());
            app.window_logic(ui.ctx());
            app.frame_ui(ui);
            super::ui(app, ui);
        });
        output.textures_delta.clear();
        let mut lost = Vec::new();
        for clipped in &output.shapes {
            pictures(&clipped.shape, &mut lost);
        }
        assert!(!lost.is_empty(), "the main window drew nothing");
        let textures = self.ctx.tex_manager();
        lost.retain(|picture| textures.read().meta(*picture).is_none());
        lost
    }

    /// Opens a chat in a window of its own, laid out twice in every frame, as
    /// when its text grows by a line. The main window must keep its icons.
    fn beside_a_busy_window(&mut self) {
        ask(Request::Chat {
            account: AccountId::first(),
            chat: ANN.into(),
        });
        self.frame();
        let extra = WINDOWS.with_borrow(|windows| {
            let [extra] = &windows.open[..] else {
                panic!("{} extra windows", windows.open.len());
            };
            extra.viewport()
        });
        self.ctx.on_end_pass(
            "fixture",
            Arc::new(move |ui| {
                if ui.ctx().viewport_id() == extra {
                    ui.ctx().request_discard("fixture");
                }
            }),
        );
        for frame in 0..20 {
            let lost = self.frame();
            assert!(lost.is_empty(), "frame {frame}: {lost:?}");
        }
        let passes = |viewport| self.ctx.cumulative_pass_nr_for(viewport);
        assert!(passes(extra) > passes(ViewportId::ROOT));
    }
}

#[test]
fn a_busy_extra_window_leaves_the_main_one_its_icons() {
    Desk::new().beside_a_busy_window();
}

#[test]
fn a_main_window_back_from_the_tray_keeps_its_icons_too() {
    let mut desk = Desk::new();
    desk.make_window();
    desk.beside_a_busy_window();
}
