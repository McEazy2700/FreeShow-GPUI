//! GPUI reports selection boundaries in UTF-16. FreeShow runs hold UTF-8
//! strings and line metadata. Split only intersecting runs and preserve
//! speaker, chord and line metadata outside the style property being edited.
pub(crate) mod tools;
use super::*;
use anyhow::Context as _;
use std::ops::Range;

fn bytes(s: &str, r: Range<usize>) -> Result<Range<usize>> {
    let mut n = 0;
    let mut start = None;
    for (at, c) in s.char_indices().chain([(s.len(), '\0')]) {
        if n == r.start {
            start = Some(at);
        }
        if n == r.end
            && let Some(a) = start
        {
            return Ok(a..at);
        }
        n += c.len_utf16();
    }
    anyhow::bail!("Invalid text selection")
}

enum Change {
    Weight,
    Italic,
    Underline,
    Strike,
    Scale(f32),
    Set(&'static str, String),
}
fn transformed(
    source: &str,
    base: &Layer,
    change: &Change,
    on: &mut Option<bool>,
) -> (&'static str, String) {
    let mut flip = |active: bool| *on.get_or_insert(!active);
    match change {
        Change::Weight => {
            let current = css(source, "font-weight").map_or(base.bold, |v| {
                v == "bold" || v.parse::<u16>().is_ok_and(|n| n >= 600)
            });
            (
                "font-weight",
                if flip(current) { "bold" } else { "normal" }.into(),
            )
        }
        Change::Italic => {
            let current = css(source, "font-style")
                .map_or(base.italic, |v| matches!(v, "italic" | "oblique"));
            (
                "font-style",
                if flip(current) { "italic" } else { "normal" }.into(),
            )
        }
        Change::Strike | Change::Underline => {
            let token = if matches!(change, Change::Strike) {
                "line-through"
            } else {
                "underline"
            };
            let prior = css(source, "text-decoration")
                .or_else(|| css(source, "text-decoration-line"))
                .unwrap_or_default();
            let mut list = prior
                .split_whitespace()
                .filter(|v| *v != "none")
                .collect::<Vec<_>>();
            let add = flip(list.contains(&token));
            list.retain(|v| *v != token);
            if add {
                list.push(token);
            }
            (
                "text-decoration",
                if list.is_empty() {
                    "none".into()
                } else {
                    list.join(" ")
                },
            )
        }
        Change::Scale(delta) => {
            let pt = css(source, "font-size")
                .and_then(|s| s.trim_end_matches("px").parse::<f32>().ok())
                .filter(|p| p.is_finite())
                .unwrap_or(base.size);
            ("font-size", format!("{}px", (pt + delta).clamp(6., 480.)))
        }
        Change::Set(k, v) => (*k, v.clone()),
    }
}
fn fallback(key: &str, base: &Layer) -> String {
    match key {
        "font-weight" => if base.bold { "bold" } else { "normal" }.into(),
        "font-style" => if base.italic { "italic" } else { "normal" }.into(),
        "color" => format!("#{:06x}", base.fg),
        "font-size" => format!("{}px", base.size),
        "font-family" => base
            .family
            .clone()
            .unwrap_or_else(|| ".SystemUIFont".into()),
        _ => "none".into(),
    }
}

fn style_ranges(item: &mut V, base: &Layer, selected: Range<usize>, style: Change) -> Result<()> {
    use crate::formatting::css_set;
    let lines = item["lines"].as_array_mut().context("Select a text box")?;
    let mut pos = 0usize;
    let mut toggle = None;
    let mut count = 0;
    let mut key = None;
    for line in lines.iter_mut() {
        let Some(runs) = line["text"].as_array_mut() else {
            pos += 1;
            continue;
        };
        let mut result = Vec::with_capacity(runs.len() + 2);
        for v in std::mem::take(runs) {
            let s = string(&v["value"]);
            let lo = selected.start.saturating_sub(pos).min(s.len());
            let hi = selected.end.saturating_sub(pos).min(s.len());
            pos += s.len();
            if lo >= hi {
                result.push(v);
                continue;
            }
            ensure!(
                s.is_char_boundary(lo) && s.is_char_boundary(hi),
                "Selection and text box disagree"
            );
            ensure!(s.len() <= 2 * 1024 * 1024, "Text too large");
            let (k, value) = transformed(string(&v["style"]), base, &style, &mut toggle);
            key = Some(k);
            for (from, to, apply) in [(0, lo, false), (lo, hi, true), (hi, s.len(), false)] {
                if from == to {
                    continue;
                }
                let mut part = v.clone();
                part["value"] = json!(&s[from..to]);
                if apply {
                    css_set(&mut part["style"], k, &value);
                }
                result.push(part);
            }
        }
        pos += 1;
        count += result.len();
        ensure!(count <= 20000, "Too many text runs in this box");
        *runs = result;
    }
    let k = key.context("Select some text first")?;
    // The first run is also the fallback for unstyled runs on import.
    // When it changes, freeze the old inherited value everywhere else.
    if selected.start == 0
        && matches!(
            k,
            "color" | "font-weight" | "font-style" | "font-family" | "font-size"
        )
    {
        let prior = fallback(k, base);
        for line in lines {
            for run in line["text"]
                .as_array_mut()
                .into_iter()
                .flatten()
                .filter(|r| r.is_object())
            {
                if css(string(&run["style"]), k).is_none() {
                    css_set(&mut run["style"], k, &prior);
                }
            }
        }
    }
    Ok(())
}

impl Desk {
    pub(super) fn inline_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        let mods = &keystroke.modifiers;
        if self.page != "Edit"
            || self.editor.chord_mode
            || self.editor.table.is_some()
            || mods.shift
            || mods.alt
            || !(mods.control || mods.platform)
            || !self.editor.body.read(cx).focus_handle(cx).is_focused(w)
        {
            return;
        }
        let what = match keystroke.key.as_str() {
            "b" => "bold",
            "i" => "italic",
            "u" => "underline",
            _ => return,
        };
        cx.stop_propagation();
        w.prevent_default();
        if event.is_held {
            return;
        }
        self.status.clear();
        if let Err(err) = self.apply_inline(&Cmd::Format(what), w, cx) {
            self.status = err.to_string();
        }
        cx.notify();
    }

    pub(super) fn apply_inline(
        &mut self,
        cmd: &Cmd,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool> {
        use gpui::EntityInputHandler;
        if self.page != "Edit" || self.editor.table.is_some() {
            return Ok(false);
        }
        let e = &self.editor;
        let change = match cmd {
            Cmd::InlinePaint(highlight, paint) => {
                ensure!(
                    (*highlight && paint == "transparent")
                        || (paint.starts_with('#')
                            && matches!(paint.len(), 7 | 9)
                            && crate::decoration::paint(paint).is_some()),
                    "Invalid text color"
                );
                Change::Set(
                    if *highlight {
                        "background-color"
                    } else {
                        "color"
                    },
                    paint.clone(),
                )
            }
            Cmd::Color(c) => Change::Set("color", format!("#{c:06x}")),
            Cmd::Format(
                mode @ ("uppercase" | "lowercase" | "capitalize" | "capitalize-line" | "none"),
            ) => Change::Set("text-transform", (*mode).to_owned()),
            Cmd::Format(style @ ("normal" | "nowrap")) => {
                Change::Set("white-space", (*style).into())
            }
            Cmd::Format(key @ ("letter-spacing" | "word-spacing" | "line-height")) => {
                let Some(tools::Tools::Colors { spacing, .. }) = &e.type_tools else {
                    anyhow::bail!("Open the text controls")
                };
                let (index, lo, hi, unit) = match *key {
                    "letter-spacing" => (0, -300., 100., "px"),
                    "word-spacing" => (1, -100., 200., "px"),
                    _ => (2, 0.1, 5., "em"),
                };
                let amount = value(&spacing[index], cx)
                    .trim()
                    .parse::<f32>()
                    .context("Enter a spacing value")?;
                ensure!((lo..=hi).contains(&amount), "Use {lo} to {hi} {unit}");
                Change::Set(key, format!("{amount}{unit}"))
            }
            Cmd::Format("bold") => Change::Weight,
            Cmd::Format("italic") => Change::Italic,
            Cmd::Format("underline") => Change::Underline,
            Cmd::Format("strike") => Change::Strike,
            Cmd::Format("+") => Change::Scale(8.),
            Cmd::Format("-") => Change::Scale(-8.),
            Cmd::Format("family") => {
                let text = value(&e.family, cx);
                let font = text.trim();
                ensure!(tools::valid(font), "Enter a font family name");
                Change::Set("font-family", font.into())
            }
            Cmd::Format("points") => {
                let px = value(&e.points, cx)
                    .trim()
                    .parse::<u16>()
                    .context("Enter a size in pixels")?;
                ensure!((6..=480).contains(&px), "Use 6 to 480 pixels");
                Change::Set("font-size", format!("{px}px"))
            }
            _ => return Ok(false),
        };
        let layer_default = matches!(
            cmd,
            Cmd::Color(_) | Cmd::Format("bold" | "italic" | "+" | "-")
        );
        if e.chord_mode {
            ensure!(layer_default, "Return to lyrics to format selected text");
            return Ok(false);
        }
        let text = value(&e.body, cx);
        if text.is_empty() {
            ensure!(layer_default, "Enter slide text first");
            return Ok(false);
        }
        let utf16 = e
            .body
            .update(cx, |state, cx| state.selected_text_range(false, w, cx))
            .map(|r| r.range)
            .unwrap_or_default();
        let selected = if utf16.is_empty() {
            0..text.len()
        } else {
            bytes(&text, utf16)?
        };
        let mut layer = e.style.clone();
        layer.text = text;
        let mut item = e
            .inline
            .clone()
            .unwrap_or_else(|| self.show().data["slides"][&e.cue.id]["items"][layer.item].clone());
        if item.is_null() {
            item = make_item(&layer.text);
        }
        ensure!(
            item.is_object() && item["lines"].is_array(),
            "Select a text box"
        );
        crate::formatting::update(&mut item, &layer, e.styled);
        let base = Layer::read(layer.item, &item);
        ensure!(base.text == layer.text, "Selection and text box disagree");
        style_ranges(&mut item, &base, selected, change)?;
        self.editor.style = Layer::read(layer.item, &item);
        self.editor.inline = Some(item);
        self.editor.styled = true;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::{Change, bytes, style_ranges};
    use crate::show::{Layer, css, make_item, string};
    use serde_json::json;
    #[test]
    fn utf16_emoji_ranges_and_surrogate_boundaries() {
        let text = "𝄞 café🎉\n短い";
        assert_eq!(&text[bytes(text, 3..9).unwrap()], "café🎉");
        assert_eq!(&text[bytes(text, 7..11).unwrap()], "🎉\n短");
        for bad in [1..2, 5..8, 6..55, 9..1] {
            assert!(bytes(text, bad).is_err());
        }
    }
    #[test]
    fn highlight_crosses_original_runs_lines_and_keeps_annotations() {
        let mut item = json!({"type":"text","lines":[{"text":[{"value":"A🙂","style":"font-size:32px;color:#000011;","lang":"el"},{"value":" 海","style":"font-size:66px;"}],"chords":[{"key":"G"}]},{"text":[{"value":"Bcd","style":"font-style:italic;"}]}]});
        let layer = Layer::read(0, &item);
        let end = layer.text.find('c').unwrap();
        style_ranges(
            &mut item,
            &layer,
            1..end,
            Change::Set("color", "#aa2211".into()),
        )
        .unwrap();
        let lines = &item["lines"];
        assert_eq!(lines[0]["text"][1]["lang"], "el");
        assert_eq!(lines[0]["text"][1]["value"], "🙂");
        assert_eq!(lines[0]["chords"][0]["key"], "G");
        assert_eq!(lines[1]["text"][1]["style"], "font-style:italic;");
        assert_eq!(lines[1]["text"][1]["value"], "cd");
        for run in [
            &lines[0]["text"][1],
            &lines[0]["text"][2],
            &lines[1]["text"][0],
        ] {
            assert_eq!(css(string(&run["style"]), "color"), Some("#aa2211"));
        }
        assert_eq!(Layer::read(0, &item).text, layer.text);
    }
    #[test]
    fn untouched_words_do_not_inherit_the_new_leading_color() {
        let mut item = make_item("abc");
        item["lines"][0]["text"][0]["style"] = json!("");
        let base = Layer::read(0, &item);
        style_ranges(
            &mut item,
            &base,
            0..2,
            Change::Set("color", "#113355".into()),
        )
        .unwrap();
        let run = &item["lines"][0]["text"][1];
        assert_eq!(
            css(string(&run["style"]), "color"),
            Some(format!("#{:06x}", base.fg).as_str())
        );
    }
    #[test]
    fn highlight_can_be_cleared_without_affecting_other_runs_or_chords() {
        let mut item = make_item("🙂空 café");
        item["lines"][0]["chords"] = json!([{"key":"C","pos":1}]);
        let base = Layer::read(0, &item);
        for paint in ["#0cd821cc", "transparent"] {
            style_ranges(
                &mut item,
                &base,
                bytes(&base.text, 0..3).unwrap(),
                Change::Set("background-color", paint.into()),
            )
            .unwrap();
            let line = &item["lines"][0];
            assert_eq!(line["chords"][0]["pos"], 1);
            assert_eq!(line["text"][0]["value"], "🙂空");
            assert_eq!(
                css(string(&line["text"][0]["style"]), "background-color"),
                Some(paint)
            );
            assert_eq!(
                css(string(&line["text"][1]["style"]), "background-color"),
                None
            );
            assert_eq!(Layer::read(0, &item).text, base.text);
        }
    }
    #[test]
    fn decoration_toggles_independently() {
        let mut item = make_item("xyz");
        let base = Layer::read(0, &item);
        for kind in [Change::Underline, Change::Strike, Change::Underline] {
            style_ranges(&mut item, &base, 0..3, kind).unwrap();
        }
        assert_eq!(
            css(
                string(&item["lines"][0]["text"][0]["style"]),
                "text-decoration"
            ),
            Some("line-through")
        );
    }
}
