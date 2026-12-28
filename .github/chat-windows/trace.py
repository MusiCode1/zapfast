"""Lets a demo run tell what it draws, and have a tray item.

Changes the checkout of a CI run only: nothing here is ever committed.
Run last on top of upstream's 6bce24b.
"""

import pathlib


def insert(path, anchor, text, before=False):
    source = pathlib.Path(path)
    code = source.read_text()
    assert code.count(anchor) == 1, (path, anchor, code.count(anchor))
    source.write_text(
        code.replace(anchor, text + anchor if before else anchor + text)
    )


insert(
    "src/app.rs",
    "        Self::headless_waking(dirs, settings, waker.clone()).0\n    }\n",
    """
    fn traced(mut self, waker: &Waker) -> Self {
        self.tray_allowed = true;
        self.spawn_tray_if_wanted();
        let waker = waker.clone();
        // Something for the windows to show, as events of the link would.
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(std::time::Duration::from_millis(200));
                waker.wake();
            }
        });
        self
    }
""",
)
source = pathlib.Path("src/app.rs")
code = source.read_text()
call = "        Self::headless_waking(dirs, settings, waker.clone()).0\n    }\n"
code = code.replace(call, call.replace(".0\n", ".0.traced(waker)\n"))
code += """
pub(crate) fn trace(what: &str) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    eprintln!("TRACE {now} {what}");
}
"""
source.write_text(code)
insert(
    "src/app.rs",
    "            crate::ui::show(self, ui);\n            self.settle_spring_load();\n",
    '            trace("main");\n',
    before=True,
)
insert(
    "src/app.rs",
    "    pub fn window_logic(&mut self, ctx: &egui::Context) {\n",
    '        trace("logic");\n',
)
insert(
    "src/app/windows.rs",
    "        crate::ui::show_chat_window(self, ui);\n",
    '        super::trace(&format!("chat{id}"));\n'
    '        if std::path::Path::new(&std::env::var("DESK").unwrap()).join("busy").exists() {\n'
    '            ctx.request_repaint();\n'
    '        }\n',
    before=True,
)
