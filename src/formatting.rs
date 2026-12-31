//! Apply plain text edits to the original inline runs. Keep untouched ranges,
//! line metadata, chords, dynamic keys and unrelated CSS properties intact.
use crate::show::{Layer, string};
use serde_json::{Value as V, json};

fn line_text(line: &V) -> String {
    line["text"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| string(&r["value"]))
        .collect()
}
fn shared(a: &str, b: &str) -> usize {
    a.chars()
        .zip(b.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum()
}
fn patch_line(line: &mut V, text: &str) {
    let before = line_text(line);
    if before == text {
        return;
    }
    let prefix = shared(&before, text);
    let suffix = before[prefix..]
        .chars()
        .rev()
        .zip(text[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let end = before.len() - suffix;
    let inserted = &text[prefix..text.len() - suffix];
    crate::chords::reanchor(line, &before, prefix, end, inserted);
    let mut offset = 0;
    let mut replaced = false;
    let mut result = vec![];
    for run in line["text"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v.is_object())
    {
        let old = string(&run["value"]);
        let stop = offset + old.len();
        let mut value = old[..prefix.saturating_sub(offset).min(old.len())].to_string();
        if !replaced && (stop > prefix || stop == before.len()) {
            value.push_str(inserted);
            replaced = true;
        }
        value.push_str(&old[end.saturating_sub(offset).min(old.len())..]);
        if !value.is_empty() || old.is_empty() {
            let mut updated = run.clone();
            updated["value"] = json!(value);
            result.push(updated);
        }
        offset = stop;
    }
    if result.is_empty() {
        let style = string(&line["text"][0]["style"]);
        result.push(json!({"value":text,"style":style}));
    }
    line["text"] = V::Array(result);
}

pub(crate) fn css_set(v: &mut V, key: &str, value: &str) {
    let mut result = format!("{key}:{value};");
    for entry in string(v).split(';').filter(|s| !s.is_empty()) {
        if entry.split(':').next().map(str::trim) != Some(key) {
            result.push_str(entry);
            result.push(';');
        }
    }
    *v = json!(result);
}

pub fn update(item: &mut V, layer: &Layer, styled: bool) {
    let original = Layer::read(layer.item, item);
    let Some(lines) = item["lines"].as_array_mut() else {
        return;
    };
    if original.text != layer.text {
        let values: Vec<_> = layer.text.split('\n').collect();
        let prefix = lines
            .iter()
            .zip(&values)
            .take_while(|(l, t)| line_text(l) == **t)
            .count();
        let suffix = lines[prefix..]
            .iter()
            .rev()
            .zip(values[prefix..].iter().rev())
            .take_while(|(l, t)| line_text(l) == **t)
            .count();
        let style = lines
            .get(prefix.saturating_sub(1))
            .map(|l| string(&l["text"][0]["style"]))
            .unwrap_or("")
            .to_owned();
        let old_end = lines.len() - suffix;
        let new_end = values.len() - suffix;
        let edits = values[prefix..new_end]
            .iter()
            .enumerate()
            .map(|(i, text)| {
                let mut line = lines[prefix..old_end]
                    .get(i)
                    .filter(|s| s.is_object())
                    .cloned()
                    .unwrap_or_else(|| json!({"align":"","text":[{"style":style,"value":""}]}));
                patch_line(&mut line, text);
                line
            })
            .collect::<Vec<_>>();
        lines.splice(prefix..old_end, edits);
    }
    if !styled {
        return;
    }
    for line in lines.iter_mut().filter(|v| v.is_object()) {
        if layer.align != original.align {
            css_set(&mut line["align"], "text-align", &layer.align);
        }
        for run in line["text"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .filter(|v| v.is_object())
        {
            let style = &mut run["style"];
            if layer.fg != original.fg {
                css_set(style, "color", &format!("#{:06x}", layer.fg));
            }
            if layer.size != original.size {
                css_set(style, "font-size", &format!("{}px", layer.size));
            }
            if layer.bold != original.bold {
                css_set(
                    style,
                    "font-weight",
                    if layer.bold { "bold" } else { "normal" },
                );
            }
            if layer.italic != original.italic {
                css_set(
                    style,
                    "font-style",
                    if layer.italic { "italic" } else { "normal" },
                );
            }
        }
    }
    if layer.click_reveal != original.click_reveal {
        item["clickReveal"] = json!(layer.click_reveal);
    }
    if layer.line_reveal != original.line_reveal {
        item["lineReveal"] = json!(layer.line_reveal);
    }
    if layer.vertical != original.vertical {
        css_set(&mut item["align"], "align-items", &layer.vertical);
    }
    if layer.align != original.align {
        css_set(&mut item["align"], "text-align", &layer.align);
    }
    if layer.bounds != original.bounds {
        for (key, v) in ["left", "top", "width", "height"]
            .into_iter()
            .zip(layer.bounds)
        {
            css_set(&mut item["style"], key, &format!("{v}px"));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_keep_unaffected_spans_and_metadata() {
        let mut v = json!({"lines":[{"chords":[{"pos":0}],"text":[{"style":"color:#ff0000;","value":"Héllo "},{"style":"color:#00ff00;","value":"世界","customType":"x"}]}]});
        let mut l = Layer::read(0, &v);
        l.text = "Héllo 你好世界".into();
        l.bold = true;
        update(&mut v, &l, true);
        assert_eq!(v["lines"][0]["text"][1]["value"], "你好世界");
        assert_eq!(v["lines"][0]["text"][1]["customType"], "x");
        assert_eq!(v["lines"][0]["chords"][0]["pos"], 0);
        assert!(string(&v["lines"][0]["text"][1]["style"]).contains("#00ff00"));
        assert!(string(&v["lines"][0]["text"][0]["style"]).contains("#ff0000"));
        assert!(Layer::read(0, &v).bold);
    }
    #[test]
    fn insert_and_delete_lines_preserves_the_tail() {
        let mut v = json!({"lines":[{"text":[{"value":"A"}]},{"text":[{"value":"B","style":"font-style:italic"}],"meta":"keep"}]});
        let last = v["lines"][1].clone();
        for value in ["A\n\nNew\nB", "B", "🌿\nB", "🌿B", ""] {
            let mut l = Layer::read(0, &v);
            l.text = value.into();
            update(&mut v, &l, false);
            assert_eq!(Layer::read(0, &v).text, value);
            if value.ends_with("\nB") || value == "B" {
                assert_eq!(v["lines"].as_array().unwrap().last().unwrap(), &last);
            }
        }
    }
}
