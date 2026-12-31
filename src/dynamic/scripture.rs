use super::*;

/// Read saved scripture shows as well as temporary FreeShow dynamic-value
/// maps. The generated native passage keeps its verse reference on the
/// final line. Never treat a placeholder itself as verse text.
pub(super) fn field(show: &Show, index: usize, key: &str) -> Option<String> {
    let (num, part) = key.strip_prefix("scripture")?.split_once('_')?;
    if !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let cue = &show.cues[index];
    let data = &show.data;
    let slide = &data["slides"][&cue.id];
    let reference = &data["reference"]["data"];
    let version = if num.is_empty() {
        1
    } else {
        num.parse().unwrap_or(0usize)
    };
    let numbered = format!("scripture{version}_{part}");
    let plain = format!("scripture_{part}");
    for map in [
        &slide["customDynamicValues"],
        &slide["dynamicValues"],
        &slide["settings"]["dynamicValues"],
        &data["slideDynamicValues"][index],
        &data["dynamicValues"][index],
        &data["dynamicValues"],
        &data["settings"]["dynamicValues"],
        &reference["dynamicValues"],
    ] {
        for k in [
            key,
            numbered.as_str(),
            if version == 1 { plain.as_str() } else { "" },
        ] {
            if k.is_empty() || map[k].is_null() {
                continue;
            }
            if part == "reference_last"
                && index + 1 != show.cues.len()
                && slide["customDynamicValues"][k].is_null()
            {
                return Some(String::new());
            }
            let value = &map[k];
            if part == "text"
                && let Some(rows) = value.as_array()
            {
                return Some(verses(rows));
            }
            return Some(scalar(value));
        }
    }
    if data["origin"] != "scripture" && data["reference"]["type"] != "scripture" {
        return Some(String::new());
    }
    let name = data["meta"]["version"]
        .as_str()
        .or(reference["version"].as_str())
        .unwrap_or("");
    let translations = reference["translations"].as_u64().unwrap_or(1) as usize;
    if version == 0 || version > translations {
        return Some(String::new());
    }
    let full = data["meta"]["title"]
        .as_str()
        .unwrap_or_else(|| show.name());
    let current = if cue.group.contains(':') {
        cue.group.as_str()
    } else {
        full
    };
    let (chapter_label, verses) = current.rsplit_once(':').unwrap_or((current, ""));
    let (book, chapter) = chapter_label
        .rsplit_once(' ')
        .filter(|(_, c)| c.parse::<u32>().is_ok())
        .unwrap_or((chapter_label, ""));
    let text = || {
        let body = if version > 1 || translations > 1 {
            cue.layers
                .iter()
                .filter_map(crate::table::plain)
                .nth(version - 1)
                .unwrap_or("")
        } else {
            cue.text.as_str()
        };
        let lines = body.lines().filter(|line| {
            let l = line.trim();
            !l.contains("{scripture") && l != current && l != full && l != name
        });
        join(lines, "\n")
    };
    let value = match part {
        "text" => text(),
        "book" => book.to_owned(),
        "book_abbr" => reference["bookAbbr"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| book.chars().take(3).collect()),
        "chapter" if chapter.is_empty() => scalar(&reference["chapter"]),
        "chapter" => chapter.to_owned(),
        "verses" => verses.to_owned(),
        "reference" => current.to_owned(),
        "reference_full" => full.to_owned(),
        "reference_last" if index + 1 == show.cues.len() => full.to_owned(),
        "name" if !num.is_empty() => name.split(" + ").nth(version - 1).unwrap_or("").to_owned(),
        "name" => name.to_owned(),
        "name_abbr" => scalar(&reference["collection"]),
        "number" => verses
            .split(['-', '–', ','])
            .next()
            .unwrap_or("")
            .to_owned(),
        "red_jesus" | "undertitle" => scalar(&slide["settings"][part]),
        _ => String::new(),
    };
    Some(value)
}

/// FreeShow stores an array of [verse number, formatted text] pairs in
/// per-slide customDynamicValues. A zero suppresses the verse number.
fn verses(rows: &[V]) -> String {
    let mut output = String::new();
    for row in rows.iter().take(4096) {
        let number = scalar(&row[0]);
        let body = row[1].as_str().or_else(|| row.as_str()).unwrap_or("");
        if output.len() + body.len() + number.len() + 2 > LIMIT {
            break;
        }
        if !output.is_empty() && !output.ends_with(char::is_whitespace) {
            output.push(' ');
        }
        if number != "0" && !number.is_empty() {
            output.push_str(&number);
            output.push(' ');
        }
        let mut rest = body;
        while let Some((before, after)) = rest.split_once('<') {
            output.push_str(before);
            let Some((tag, tail)) = after.split_once('>') else {
                output.push('<');
                rest = after;
                break;
            };
            match tag
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('/')
            {
                "br" => output.push('\n'),
                "span" | "/span" | "strong" | "/strong" | "em" | "/em" | "b" | "/b" | "i"
                | "/i" | "u" | "/u" | "sup" | "/sup" => {}
                _ => {
                    output.push('<');
                    output.push_str(tag);
                    output.push('>');
                }
            }
            rest = tail;
        }
        output.push_str(rest);
    }
    output
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}
