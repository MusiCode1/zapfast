//! Breaks the input method's echo while a text field has focus.
//!
//! On Wayland winit reports every `done` of the text-input protocol as an
//! empty preedit, even when nothing is being composed. egui-winit, for its
//! part, sends the text field's cursor rectangle again (and commits it)
//! after every frame that had any input event. An input method such as
//! fcitx5 answers each commit with another `done`, so the empty preedit,
//! the rectangle and the `done` chase each other at the display's rate for
//! as long as the window is focused with a field in it: about half a core
//! on a 144 Hz panel (#1153).
//!
//! An empty preedit means "clear the composition", and egui's text field
//! ignores one while nothing is composed. So [`ImeEcho`] drops exactly
//! those before egui sees them: the frame then carries no event, egui-winit
//! leaves the rectangle alone, and the loop stops. Every other IME event,
//! and an empty preedit that ends a composition, passes untouched.

/// The egui plugin that drops empty preedits outside a composition.
#[derive(Default)]
pub struct ImeEcho {
    /// The windows with a composition.
    composing: egui::viewport::ViewportIdSet,
}

impl ImeEcho {
    /// Whether an `event` of `window` reaches egui, following the window's
    /// composition as it goes.
    fn keep(&mut self, window: egui::ViewportId, event: &egui::Event) -> bool {
        let egui::Event::Ime(ime) = event else {
            return true;
        };
        match ime {
            egui::ImeEvent::Preedit { text, .. } if text.is_empty() => {
                self.composing.remove(&window)
            }
            egui::ImeEvent::Preedit { .. } => {
                self.composing.insert(window);
                true
            }
            egui::ImeEvent::Commit(_) => {
                self.composing.remove(&window);
                true
            }
            _ => true,
        }
    }
}

impl egui::plugin::Plugin for ImeEcho {
    fn debug_name(&self) -> &'static str {
        "zapfast-ime-echo"
    }

    fn input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        // egui has not turned to the window yet, so the input names it.
        let window = input.viewport_id;
        if !input.focused {
            self.composing.remove(&window);
        }
        input.events.retain(|event| self.keep(window, event));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preedit(text: &str) -> egui::Event {
        egui::Event::Ime(egui::ImeEvent::Preedit {
            text: text.into(),
            active_range_chars: None,
        })
    }

    fn commit(text: &str) -> egui::Event {
        egui::Event::Ime(egui::ImeEvent::Commit(text.into()))
    }

    #[test]
    fn idle_empty_preedits_are_dropped_and_compositions_pass() {
        let mut echo = ImeEcho::default();
        // The input method's answer to each cursor rectangle.
        assert!(!echo.keep(egui::ViewportId::ROOT, &preedit("")));
        assert!(!echo.keep(egui::ViewportId::ROOT, &preedit("")));
        // A composition, cleared and committed as winit reports it.
        assert!(echo.keep(egui::ViewportId::ROOT, &preedit("ni")));
        assert!(echo.keep(egui::ViewportId::ROOT, &preedit("nih")));
        assert!(echo.keep(egui::ViewportId::ROOT, &preedit("")));
        assert!(echo.keep(egui::ViewportId::ROOT, &commit("你")));
        assert!(!echo.keep(egui::ViewportId::ROOT, &preedit("")));
        // A composition cleared without a commit (Backspace over it).
        assert!(echo.keep(egui::ViewportId::ROOT, &preedit("a")));
        assert!(echo.keep(egui::ViewportId::ROOT, &preedit("")));
        assert!(!echo.keep(egui::ViewportId::ROOT, &preedit("")));
        let key = egui::Event::Text("x".into());
        assert!(echo.keep(egui::ViewportId::ROOT, &key));
    }

    #[test]
    fn a_composition_in_one_window_lets_no_echo_into_another() {
        let mut echo = ImeEcho::default();
        let other = egui::ViewportId::from_hash_of("other");
        assert!(echo.keep(egui::ViewportId::ROOT, &preedit("ni")));
        assert!(!echo.keep(other, &preedit("")));
        assert!(echo.keep(egui::ViewportId::ROOT, &preedit("")));
    }

    /// A frame whose only event is the echo leaves egui with no events, so
    /// egui-winit does not send the cursor rectangle again, and the focused
    /// field asks for no further frame once its cursor stops blinking.
    #[test]
    fn the_echo_leaves_a_focused_field_idle() {
        let ctx = egui::Context::default();
        ctx.add_plugin(ImeEcho::default());
        let field = egui::Id::unique("field");
        ctx.memory_mut(|memory| memory.request_focus(field));
        let mut text = String::new();
        let mut events_seen = 0;
        for frame in 0..4 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(f64::from(frame)),
                    focused: true,
                    events: vec![preedit("")],
                    ..Default::default()
                },
                |ui| {
                    ui.style_mut().visuals.text_cursor.blink = false;
                    ui.add(egui::TextEdit::singleline(&mut text).id(field));
                    events_seen = ui.input(|input| input.events.len());
                },
            );
            output.textures_delta.clear();
            assert!(
                output.platform_output.ime.is_some(),
                "the field has the IME"
            );
        }
        assert_eq!(events_seen, 0);
    }
}
