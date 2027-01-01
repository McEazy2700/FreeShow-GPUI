//! Preserve every rich run, line extension and chord marker. Unlike the
//! browser editor, byte slices are only taken at UTF-8 character boundaries.
use super::{V, json};
use anyhow::{Context, Result, ensure};

fn punctuation(c: char) -> bool {
    ".,;:!?，。、；：！？".contains(c)
}
fn break_at(text: &str) -> Option<(usize, usize)> {
    let n = text.encode_utf16().count();
    let middle = n / 2;
    let mut at = 0usize;
    let mut token = false;
    let mut best = None;
    // Prefer punctuation in the center half of the line, then whitespace.
    // Do not bisect a field reference or tear an unbroken word in two.
    for (pos, ch) in text.char_indices() {
        let here = at;
        at += ch.len_utf16();
        if ch == '{' {
            token = true
        }
        if ch == '}' {
            token = false
        }
        if token || here.abs_diff(middle) > middle / 2 {
            continue;
        }
        let p = punctuation(ch);
        if !p && !ch.is_whitespace() {
            continue;
        }
        let score = here.abs_diff(middle) + if p { 0 } else { n };
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, if p { pos + ch.len_utf8() } else { pos }));
        }
    }
    let (_, at) = best?;
    let tail =
        text[at..].trim_start_matches(|c: char| punctuation(c) || "”’»）)]」』\"'".contains(c));
    let at = text.len() - tail.len();
    let left = text[..at].trim_end().len();
    let right = text.len() - tail.trim_start().len();
    (left > 0 && right < text.len()).then_some((left, right))
}

pub(super) fn value(line: &V) -> String {
    line["text"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["value"].as_str())
        .collect()
}

fn split_line(line: &V) -> Result<Option<(V, V)>> {
    let parts = line["text"].as_array().context("Missing rich text")?;
    let text = value(line);
    if text.trim().is_empty() {
        return Ok(None);
    }
    let n = text.encode_utf16().count();
    if parts.len() < 2 && n <= 18 {
        return Ok(None);
    }
    let mut boundary = None;
    if parts.len() > 1 {
        let mut run = parts.len().div_ceil(2);
        // A scripture verse number belongs with the following verse.
        if !parts[run - 1]["customType"].is_null() {
            run += 1
        }
        if run < parts.len() {
            let i: usize = parts[..run]
                .iter()
                .filter_map(|r| r["value"].as_str())
                .map(str::len)
                .sum();
            let before = &text[..i];
            let after = &text[i..];
            let in_token = before
                .rfind('{')
                .is_some_and(|k| !before[k..].contains('}'));
            let natural = before.ends_with(char::is_whitespace)
                || after.starts_with(char::is_whitespace)
                || !parts[run]["customType"].is_null()
                || before.ends_with(punctuation);
            if !in_token && natural && !before.trim().is_empty() && !after.trim().is_empty() {
                boundary = Some((
                    before.trim_end().len(),
                    text.len() - after.trim_start().len(),
                ));
            }
        }
    }
    let Some((left, right)) = boundary.or_else(|| break_at(&text)) else {
        return Ok(None);
    };
    let mut one = Vec::new();
    let mut two = Vec::new();
    let mut pos = 0;
    for part in parts {
        let s = part["value"].as_str().context("Malformed rich text run")?;
        let end = pos + s.len();
        if s.is_empty() {
            if pos < right {
                one.push(part.clone())
            } else {
                two.push(part.clone())
            }
        } else {
            if pos < left {
                let mut v = part.clone();
                v["value"] = json!(&s[..(left - pos).min(s.len())]);
                one.push(v);
            }
            if end > right {
                let mut v = part.clone();
                v["value"] = json!(&s[right.saturating_sub(pos)..]);
                two.push(v);
            }
        }
        pos = end;
    }
    let (mut a, mut b) = (line.clone(), line.clone());
    a["text"] = V::Array(one);
    b["text"] = V::Array(two);
    if !line["chords"].is_null() {
        let marks = line["chords"].as_array().context("Invalid chord markers")?;
        let offset = text[..right].encode_utf16().count() as u64;
        let end = text[..left].encode_utf16().count() as u64;
        let (mut first, mut second) = (vec![], vec![]);
        for mark in marks {
            let p = mark["pos"].as_u64().context("Invalid chord position")?;
            if p < end {
                first.push(mark.clone())
            } else {
                let mut m = mark.clone();
                m["pos"] = json!(p.saturating_sub(offset));
                second.push(m);
            }
        }
        a["chords"] = V::Array(first);
        b["chords"] = V::Array(second);
    }
    Ok(Some((a, b)))
}

pub(super) fn lines(item: &V, reference: Option<&str>) -> Result<Option<(Vec<V>, Vec<V>)>> {
    let Some(lines) = item["lines"].as_array() else {
        return Ok(None);
    };
    ensure!(lines.len() <= 20_000, "Too many text lines");
    let footer = lines.last().filter(|l| {
        reference.is_some_and(|r| {
            let text = value(l);
            !r.is_empty() && (text.trim() == r || text.contains("  ·  "))
        })
    });
    let body = &lines[..lines.len() - usize::from(footer.is_some())];
    let nonempty = body
        .iter()
        .enumerate()
        .filter_map(|(i, line)| (!value(line).trim().is_empty()).then_some(i))
        .collect::<Vec<_>>();
    let (mut first, mut second) = match nonempty.as_slice() {
        [] => return Ok(None),
        &[i] => {
            let Some((a, b)) = split_line(&body[i])? else {
                return Ok(None);
            };
            let mut one = body[..i].to_vec();
            one.push(a);
            let mut two = vec![b];
            two.extend_from_slice(&body[i + 1..]);
            (one, two)
        }
        _ => {
            let at = nonempty[nonempty.len().div_ceil(2)];
            (body[..at].to_vec(), body[at..].to_vec())
        }
    };
    if let Some(footer) = footer {
        first.push(footer.clone());
        second.push(footer.clone());
    }
    Ok(Some((first, second)))
}

// A native passage stores plain text. Imported FreeShow scripture may use
// rows of [verse, text], delimited by little disableTemplate number runs.
fn verses(lines: &[V], first: &str) -> Vec<V> {
    let mut out = vec![];
    let mut number = first;
    let mut text = String::new();
    for line in lines {
        for run in line["text"].as_array().into_iter().flatten() {
            let v = run["value"].as_str().unwrap_or_default();
            if run["customType"]
                .as_str()
                .is_some_and(|k| k.contains("disableTemplate"))
            {
                if !text.trim().is_empty() {
                    out.push(json!([number, text.trim()]));
                }
                text.clear();
                number = v.trim();
            } else {
                text.push_str(v)
            }
        }
        text.push('\n');
    }
    if !text.trim().is_empty() {
        out.push(json!([number, text.trim()]));
    }
    out
}

pub(super) fn scripture(a: &mut V, b: &mut V, item: usize, has_footer: bool) {
    let mut keys = vec![format!("scripture{}_text", item + 1)];
    if item == 0 {
        keys.push("scripture_text".into())
    }
    for k in keys {
        let original = &a["customDynamicValues"][&k];
        if !original.is_string() && !original.is_array() {
            continue;
        }
        let number = original[0][0].as_str().unwrap_or("0");
        let payload = |slide: &V, first: &str| {
            let lines = slide["items"][item]["lines"].as_array().unwrap();
            let body = &lines[..lines.len() - usize::from(has_footer)];
            if original.is_array() {
                V::Array(verses(body, first))
            } else {
                V::String(body.iter().map(value).collect::<Vec<_>>().join("\n"))
            }
        };
        let (one, two) = (payload(a, number), payload(b, "0"));
        a["customDynamicValues"][&k] = one;
        b["customDynamicValues"][&k] = two;
    }
}
