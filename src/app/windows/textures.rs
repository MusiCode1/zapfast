//! The icons' textures, which every window draws from.
//!
//! egui has a texture for every size an `.svg` is drawn at. After each pass of
//! a window it frees the sizes not drawn lately, going by how many passes that
//! one window has had. An extra window that had more of them than the main one,
//! as when its text grew by a line, freed the icons the main window had just
//! drawn, before they were painted. Here they are freed once a frame, after
//! every window has drawn.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use egui::load::{DefaultTextureLoader, SizeHint, TextureLoadResult, TextureLoader};

#[derive(Default)]
pub struct Textures(Arc<Loader>);

impl Textures {
    /// Has the windows of `ctx` share their textures until [`Self::sweep`].
    /// Call it at every pass: the main window has a new context each time it
    /// comes back from the tray.
    pub fn install(&mut self, ctx: &egui::Context) {
        if !ctx.is_loader_installed(Loader::ID) {
            self.0 = Arc::default();
            ctx.add_texture_loader(self.0.clone());
        }
    }

    /// Frees the sizes no window drew. Call it once a frame, after every
    /// window has drawn, with or without extra windows open.
    pub fn sweep(&self) {
        let frame = self.0.frames.fetch_add(1, Ordering::Relaxed) + 1;
        self.0.egui.end_pass(frame);
    }
}

/// egui's own loader, but for `end_pass`, whose part [`Textures::sweep`] takes.
#[derive(Default)]
struct Loader {
    egui: DefaultTextureLoader,
    frames: AtomicU64,
}

impl Loader {
    const ID: &'static str = concat!(module_path!(), "::Loader");
}

impl TextureLoader for Loader {
    fn id(&self) -> &str {
        Self::ID
    }

    fn load(
        &self,
        ctx: &egui::Context,
        uri: &str,
        options: egui::TextureOptions,
        size: SizeHint,
    ) -> TextureLoadResult {
        self.egui.load(ctx, uri, options, size)
    }

    fn forget(&self, uri: &str) {
        self.egui.forget(uri);
    }

    fn forget_all(&self) {
        self.egui.forget_all();
    }

    fn byte_size(&self) -> usize {
        self.egui.byte_size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICON: &str = "bytes://fixture.svg";
    const SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
        <path d="M0 0h8v8z"/></svg>"#;

    /// The texture of the icon, drawn at `side` points.
    fn icon(ctx: &egui::Context, side: u32) -> egui::TextureId {
        let size = SizeHint::Size {
            width: side,
            height: side,
            maintain_aspect_ratio: true,
        };
        match ctx.try_load_texture(ICON, Default::default(), size) {
            Ok(egui::load::TexturePoll::Ready { texture }) => texture.id,
            Ok(_) => panic!("the icon is still loading"),
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn a_size_is_let_go_once_no_window_draws_it() {
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        ctx.include_bytes(ICON, SVG);
        ctx.set_embed_viewports(false);
        egui::Context::set_immediate_viewport_renderer(|ctx, mut window| {
            let mut input = egui::RawInput {
                viewport_id: window.ids.this,
                ..Default::default()
            };
            input.viewports.entry(window.ids.this).or_default();
            let mut output = ctx.run_ui(input, |ui| (window.viewport_ui_cb)(ui));
            output.textures_delta.clear();
        });
        let extra = egui::ViewportId::from_hash_of("extra");
        let kept = |id| ctx.tex_manager().read().meta(id).is_some();
        let mut textures = Textures::default();
        let mut large = None;
        for frame in 0..8 {
            let mut small = None;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let ctx = ui.ctx();
                textures.install(ctx);
                small = Some(icon(ctx, 16));
                if frame < 5 {
                    ctx.show_viewport_immediate(extra, Default::default(), |ui, _| {
                        // Laid out twice a frame, so its count runs ahead.
                        ui.ctx().request_discard("fixture");
                        large = Some(icon(ui.ctx(), 32));
                    });
                }
                textures.sweep();
            });
            output.textures_delta.clear();
            assert!(small.is_some_and(kept), "the main window's, frame {frame}");
            if frame < 5 {
                assert!(large.is_some_and(kept), "the extra one's, frame {frame}");
            }
        }
        assert!(!large.is_some_and(kept), "a size no window draws is let go");
    }
}
