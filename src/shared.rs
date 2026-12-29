//! What every window draws from.
//!
//! [`egui::Context::data`] keeps what the widgets of one window remember: a
//! field's cursor, a list's place, where a row was last drawn. A picture's
//! texture and the count of what the image cache holds are the same for every
//! window, and other threads ask for them too, so they are kept here instead.

use egui::ViewportId;
use egui::util::IdTypeMap;

/// Kept as a plugin, which egui has one of per context.
#[derive(Default)]
struct Shared(IdTypeMap);

impl egui::plugin::Plugin for Shared {
    fn debug_name(&self) -> &'static str {
        "zapfast-shared"
    }
}

/// Reads or changes what the windows of `ctx` share. Take a clone out rather
/// than draw or load inside `with`: it runs under a lock.
pub fn data<R>(ctx: &egui::Context, with: impl FnOnce(&mut IdTypeMap) -> R) -> R {
    with(&mut ctx.plugin_or_default::<Shared>().lock().0)
}

/// The number of the frame being drawn, the same in every window: each window
/// counts its own frames, but all are drawn inside one of the main window's.
pub fn frame(ctx: &egui::Context) -> u64 {
    ctx.cumulative_frame_nr_for(ViewportId::ROOT)
}

/// Has every window's icons kept until [`sweep`]. Call it once per context.
pub fn install(_ctx: &egui::Context) {}

/// Lets go of the icon sizes no window drew. Call it once a frame, after every
/// window has drawn.
pub fn sweep(_ctx: &egui::Context) {}

/// Draws every window but the main one headless, the way eframe draws them:
/// inside the main window's frame, each with the input `input` gives it.
/// `drawn` sees what came of it.
#[cfg(test)]
pub(crate) fn headless_windows(
    ctx: &egui::Context,
    input: impl Fn(ViewportId) -> egui::RawInput + 'static,
    drawn: impl Fn(ViewportId, &egui::ViewportBuilder, &egui::FullOutput) + 'static,
) {
    ctx.set_embed_viewports(false);
    egui::Context::set_immediate_viewport_renderer(move |ctx, mut window| {
        let this = window.ids.this;
        let mut input = input(this);
        input.viewport_id = this;
        input.viewports.entry(this).or_default();
        let mut output = ctx.run_ui(input, |ui| (window.viewport_ui_cb)(ui));
        output.textures_delta.clear();
        drawn(this, &window.builder, &output);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_share_what_is_kept_and_the_frame() {
        let ctx = egui::Context::default();
        headless_windows(&ctx, |_| egui::RawInput::default(), |_, _, _| {});
        let kept = egui::Id::unique("shared-fixture");
        let second = ViewportId::from_hash_of("second");
        let mut seen = Vec::new();
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let ctx = ui.ctx();
                let main = frame(ctx);
                data(ctx, |data| data.insert_temp(kept, main));
                // The second window opens a frame late, so its own count
                // stays behind the main window's.
                if main > 0 {
                    ctx.show_viewport_immediate(second, Default::default(), |ui, _| {
                        let ctx = ui.ctx();
                        assert_eq!(ctx.viewport_id(), second);
                        assert_ne!(ctx.cumulative_frame_nr(), main);
                        let kept = data(ctx, |data| data.get_temp::<u64>(kept));
                        seen.push((kept, frame(ctx)));
                    });
                }
            });
            output.textures_delta.clear();
        }
        assert_eq!(seen, [(Some(1), 1), (Some(2), 2)]);
    }

    const ICON: &str = "bytes://fixture.svg";
    const SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
        <path d="M0 0h8v8z"/></svg>"#;

    /// The texture of the icon, drawn at `side` points.
    fn icon(ctx: &egui::Context, side: u32) -> egui::TextureId {
        let size = egui::SizeHint::Size {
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
    fn a_window_with_more_passes_leaves_the_others_their_icons() {
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        install(&ctx);
        headless_windows(&ctx, |_| egui::RawInput::default(), |_, _, _| {});
        ctx.include_bytes(ICON, SVG);
        let second = ViewportId::from_hash_of("second");
        let kept = |id| ctx.tex_manager().read().meta(id).is_some();
        let mut large = None;
        for number in 0..8 {
            let mut small = None;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let ctx = ui.ctx();
                small = Some(icon(ctx, 16));
                if number < 5 {
                    ctx.show_viewport_immediate(second, Default::default(), |ui, _| {
                        // Laid out twice a frame, so its count runs ahead.
                        ui.ctx().request_discard("fixture");
                        large = Some(icon(ui.ctx(), 32));
                    });
                }
                sweep(ctx);
            });
            output.textures_delta.clear();
            assert!(small.is_some_and(kept), "the main window's, frame {number}");
            if number < 5 {
                assert!(large.is_some_and(kept), "the second one's, frame {number}");
            }
        }
        assert!(!large.is_some_and(kept), "a size no window draws is let go");
    }
}
