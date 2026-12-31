//! Chords are attached to lyric lines, independent of their styled runs.
//! Only the stage and the operator's annotation mode render these marks.
mod notation;
mod render;
#[cfg(test)]
mod tests;
use crate::{Cmd, Desk, Editor, Show, col, row, value};
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use gpui_component::input::Input;
pub use notation::{
    Sheet, apply, encode, parse, parse_line, reanchor, transpose_show, transpose_text,
};
pub use render::{Frame, Setting, Style, standard};

#[derive(Clone, Debug)]
pub enum Action {
    Open,
    Cancel,
    Insert(&'static str),
    Transpose(i8),
    Detect,
    Export,
}
fn button(cx: &Context<Desk>, label: impl Into<String>, cmd: Cmd) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("chord-{cmd:?}")))
        .h(px(27.))
        .px_2()
        .bg(crate::theme::chrome(0x373b4e))
        .hover(|d| d.bg(crate::theme::chrome(0x55596f)))
        .cursor_pointer()
        .flex_none()
        .child(label.into())
        .on_click(cx.listener(move |d, _, w, cx| d.handle(cmd.clone(), w, cx)))
}
pub fn stage_controls(style: Style, cx: &Context<Desk>) -> Div {
    let cmd = |option| Cmd::Stage(crate::stage::Action::ChordOption(option));
    let mut controls = row().gap_1().flex_wrap().child(
        button(
            cx,
            if style.enabled {
                "✓ Chords"
            } else {
                "○ Chords"
            },
            cmd(Setting::Show),
        )
        .when(style.enabled, |b| b.bg(crate::theme::chrome(0xbc1667))),
    );
    if style.enabled {
        controls = controls
            .child(button(cx, "Smaller", cmd(Setting::Size(-5))))
            .child(format!("{}%", style.size))
            .child(button(cx, "Larger", cmd(Setting::Size(5))))
            .child(button(cx, "Color", cmd(Setting::Color)).text_color(rgb(style.color)))
            .child(button(cx, "−1", cmd(Setting::Shift(-1))))
            .child(format!("Stage {:+}", style.shift))
            .child(button(cx, "+1", cmd(Setting::Shift(1))));
    }
    controls
}
impl Editor {
    pub fn body_changed(&self, cx: &App) -> bool {
        let raw = value(&self.body, cx);
        if self.chord_mode {
            raw != notation::encode(&self.style.text, self.style.chords.as_deref())
        } else {
            raw != self.style.text
        }
    }
    pub fn lyric_body(&self, cx: &App) -> (String, Option<Sheet>) {
        let raw = value(&self.body, cx);
        if self.chord_mode {
            if raw == notation::encode(&self.style.text, self.style.chords.as_deref()) {
                return (self.style.text.clone(), None);
            }
            let (text, sheet) = parse(&raw);
            (text, Some(sheet))
        } else {
            (raw, None)
        }
    }
}
impl Desk {
    pub fn chord_editor(&self, width: f32, cx: &Context<Self>) -> Div {
        let editor = &self.editor;
        let mut panel = col()
            .flex_none()
            .gap_1()
            .child(Input::new(&editor.body).h(px(114.)));
        if !editor.chord_mode {
            let mut header = row().gap_2().flex_wrap().child(button(
                cx,
                "Edit chords",
                Cmd::Chords(Action::Open),
            ));
            if let Some(sheet) = &editor.style.chords {
                let count = sheet.0.iter().map(Vec::len).sum::<usize>();
                header = header.child(format!("{count} chords on stage"));
            }
            return panel.child(header);
        }
        let field = value(&editor.body, cx);
        let (text, sheet) = parse(&field);
        let symbols = row()
            .flex_wrap()
            .gap_1()
            .child("Insert")
            .children(
                ["C", "D", "E", "F", "G", "A", "B"]
                    .map(|s| button(cx, s, Cmd::Chords(Action::Insert(s)))),
            )
            .child(button(cx, "Detect chord rows", Cmd::Chords(Action::Detect)));
        let transpose = row()
            .flex_wrap()
            .gap_1()
            .child("This box")
            .child(button(cx, "−1", Cmd::Chords(Action::Transpose(-1))))
            .child(button(cx, "+1", Cmd::Chords(Action::Transpose(1))))
            .child("Entire show")
            .child(button(cx, "−1", Cmd::ChordShow(-1)))
            .child(button(cx, "+1", Cmd::ChordShow(1)));
        let preview = Frame {
            width: (width - 44.).max(120.),
            height: 120.,
            font_size: 32.,
            color: 0xffffff,
            bold: false,
            align: "left",
            style: Style {
                enabled: true,
                ..Default::default()
            },
        }
        .preview(&text, &sheet, &self.fonts)
        .bg(crate::theme::chrome(0x101018));
        panel = panel
            .child(div().text_color(crate::theme::chrome(0xaeb9d1)).child(
                "Place [chord] before a syllable. Escape literal brackets with a backslash.",
            ))
            .child(symbols)
            .child(transpose)
            .child(preview)
            .child(
                row()
                    .gap_1()
                    .flex_wrap()
                    .child(button(cx, "Export ChordPro", Cmd::Chords(Action::Export)))
                    .child(button(cx, "Cancel chords", Cmd::Chords(Action::Cancel)))
                    .child(
                        button(cx, "Apply chords", Cmd::Apply).bg(crate::theme::chrome(0xbc1667)),
                    ),
            );
        panel
    }
    pub fn begin_chords(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let e = &mut self.editor;
        let marked = notation::encode(&e.style.text, e.style.chords.as_deref());
        e.chord_mode = true;
        e.body.update(cx, |f, cx| {
            f.set_value(marked, w, cx);
            f.focus(w, cx);
        });
    }
    pub fn chord_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use self::Action::*;
        ensure!(self.page == "Edit", "Open the editor first");
        let e = &self.editor;
        match action {
            Open => {
                if e.changed(self.show(), cx) {
                    self.execute(Cmd::Apply, w, cx)?;
                }
                self.begin_chords(w, cx);
            }
            Cancel => {
                let text = e.style.text.clone();
                e.body.update(cx, |f, cx| f.set_value(text, w, cx));
                self.editor.chord_mode = false;
            }
            Insert(symbol) => {
                e.body.update(cx, |f, cx| {
                    f.insert(format!("[{symbol}]"), w, cx);
                    f.focus(w, cx);
                });
            }
            Detect | Transpose(_) => {
                let input = value(&e.body, cx);
                let output = if let Transpose(step) = action {
                    notation::transpose_text(&input, step)
                } else {
                    notation::detect(&input)?
                };
                ensure!(output != input, "No chord changes");
                e.body.update(cx, |f, cx| {
                    f.set_value(output, w, cx);
                    f.focus(w, cx);
                });
            }
            Export => {
                let mut show = self.show().clone();
                if e.changed(&show, cx) {
                    e.commit(&mut show, cx)?;
                    show.compile()?;
                }
                let safe = show
                    .name()
                    .replace(['/', '\\', ':', '?', '<', '>', '|', '*', '"'], "_");
                let dialog = cx.prompt_for_new_path(
                    &dirs::document_dir().unwrap_or_else(crate::home),
                    Some(&format!("{safe}.cho")),
                );
                let exec = cx.background_executor().clone();
                cx.spawn(async move |this, cx| {
                    let result = match dialog.await {
                        Ok(Ok(Some(mut path))) => {
                            if path.extension().is_none() {
                                path.set_extension("cho");
                            }
                            exec.spawn(async move {
                                let text = export(&show)?;
                                crate::show::save(&path, text.as_bytes())
                            })
                            .await
                        }
                        Ok(Err(e)) => Err(e),
                        _ => return,
                    };
                    let _ = this.update(cx, |d, cx| {
                        d.status =
                            result.map_or_else(|e| e.to_string(), |_| "ChordPro exported".into());
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        Ok(())
    }
}
fn export(show: &Show) -> Result<String> {
    let clean = |s: &str| s.replace(['\r', '\n', '{', '}'], " ");
    let mut out = format!("{{title: {}}}\n", clean(show.name()));
    for key in [
        "key",
        "artist",
        "composer",
        "author",
        "copyright",
        "year",
        "tempo",
        "capo",
        "CCLI",
    ] {
        if let Some(v) = show.data["meta"][key].as_str().filter(|s| !s.is_empty()) {
            out.push_str(&format!("{{{key}: {}}}\n", clean(v)));
        }
    }
    let mut lines = 0;
    for cue in &show.cues {
        let mut page = String::new();
        for layer in cue
            .layers
            .iter()
            .filter(|l| l.editable && l.image.is_none())
        {
            let body = notation::encode(&layer.text, layer.chords.as_deref());
            for line in body.split('\n') {
                if line.trim_start().starts_with(['#', '{']) {
                    let n = line.len() - line.trim_start().len();
                    page.push_str(&line[..n]);
                    page.push('\\');
                    page.push_str(&line[n..]);
                } else {
                    page.push_str(line);
                }
                page.push('\n');
            }
        }
        if page.trim().is_empty() {
            continue;
        }
        out.push_str(&format!("\n{{start_of_verse: {}}}\n", clean(&cue.group)));
        out.push_str(&page);
        out.push_str("{end_of_verse}\n");
        lines += 1;
        ensure!(
            out.len() <= 4 * 1024 * 1024,
            "ChordPro text exceeds the 4 MiB import size"
        );
    }
    ensure!(lines > 0, "No lyrics or chords in this layout");
    Ok(out)
}
