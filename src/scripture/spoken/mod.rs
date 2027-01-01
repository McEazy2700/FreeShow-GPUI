//! Local, candidate-only recognition of spoken Bible references. No raw
//! caption is saved and only references present in the edition can appear.
mod numbers;
#[cfg(test)]
mod tests;

use super::edition::{Book, Edition};
use numbers::{join, prefix, read};

#[derive(Debug, PartialEq)]
pub(super) struct Suggestion {
    pub title: String,
    pub rows: Vec<usize>,
}

fn word(tokens: &[String], i: usize) -> &str {
    tokens.get(i).map_or("", String::as_str)
}

fn tokens(raw: &str) -> Vec<String> {
    let mut result = Vec::<String>::new();
    let mut s = String::new();
    // A sentinel flushes the final word through the same ordinal handling.
    let mut chars = raw
        .chars()
        .flat_map(char::to_lowercase)
        .chain([' '])
        .peekable();
    let mut digit = false;
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() && (s.is_empty() || digit == c.is_ascii_digit()) {
            digit = c.is_ascii_digit();
            s.push(c);
            continue;
        }
        if !s.is_empty() {
            if !(matches!(s.as_str(), "st" | "nd" | "rd" | "th" | "er")
                && result
                    .last()
                    .is_some_and(|v| v.bytes().all(|c| c.is_ascii_digit())))
            {
                result.push(std::mem::take(&mut s));
            } else {
                s.clear();
            }
        }
        if c.is_alphanumeric() {
            digit = c.is_ascii_digit();
            s.push(c);
        } else if matches!(c, ':' | '–' | '—' | ';')
            || c == '-' && (digit || !chars.peek().is_some_and(|c| c.is_alphabetic()))
            || matches!(c, '.' | ',') && digit && chars.peek().is_some_and(|c| c.is_ascii_digit())
        {
            result.push(
                match c {
                    '-' | '–' | '—' => "-",
                    ',' => ",",
                    ';' => ";",
                    _ => ":",
                }
                .into(),
            );
        }
    }
    result
}

fn chapter(s: &str) -> bool {
    matches!(
        s,
        "chapter"
            | "chapitre"
            | "capítulo"
            | "capitulo"
            | "kapitel"
            | "capitolo"
            | "hoofdstuk"
            | "kapittel"
    )
}
fn verse(s: &str) -> bool {
    matches!(
        s,
        "verse"
            | "verses"
            | "verset"
            | "versets"
            | "versículos"
            | "versículo"
            | "versiculos"
            | "versiculo"
            | "versetto"
            | "versetti"
            | "versen"
            | "vers"
    )
}
fn of(s: &str) -> bool {
    matches!(s, "of" | "de" | "du" | "del" | "von" | "van" | "av" | "di")
}
fn article(s: &str) -> bool {
    matches!(
        s,
        "the"
            | "le"
            | "la"
            | "les"
            | "el"
            | "der"
            | "die"
            | "das"
            | "den"
            | "det"
            | "il"
            | "de"
            | "het"
    )
}
fn psalm(s: &str) -> &str {
    match s {
        "psalms" | "psalmen" => "psalm",
        "psaumes" => "psaume",
        "salmos" => "salmo",
        "salmer" => "salme",
        _ => s,
    }
}
fn matches_name(name: &[String], tail: &[String]) -> bool {
    !name.is_empty()
        && tail.len() >= name.len()
        && name.iter().zip(tail).enumerate().all(|(i, (a, b))| {
            psalm(a) == psalm(b)
                || i == 0 && name.len() > 1 && prefix(a).is_some_and(|n| Some(n) == prefix(b))
        })
}

fn previous(t: &[String], end: usize) -> Option<(u16, usize)> {
    (end.saturating_sub(8)..end).find_map(|i| {
        let (n, j) = read(t, i)?;
        (j == end).then_some((n, i))
    })
}

// Return the number in "verse sixteen of", "the third chapter of"
// and "the twenty-third Psalm" without changing the original text.
fn preceding(t: &[String], start: usize) -> (Option<u16>, Option<u16>) {
    if start == 0 {
        return (None, None);
    }
    if matches!(
        psalm(word(t, start)),
        "psalm" | "salmo" | "psaume" | "salme"
    ) && let Some((n, _)) = previous(t, start)
    {
        return (Some(n), None);
    }
    if start < 3 || !of(word(t, start - 1)) {
        return (None, None);
    }
    let kind = word(t, start - 2);
    let after = chapter(kind) || verse(kind);
    let Some((n, i)) = previous(t, start - 1 - usize::from(after)) else {
        return (None, None);
    };
    let k = if after {
        kind
    } else {
        word(t, i.wrapping_sub(1))
    };
    (chapter(k).then_some(n), verse(k).then_some(n))
}

fn parse(book: &Book, t: &[String], start: usize, mut at: usize) -> Option<String> {
    let single = book.chapters.len() == 1 && book.chapters[0].label == "1";
    let (front_ch, mut v) = preceding(t, start);
    let explicit = chapter(word(t, at));
    at += usize::from(explicit);
    let mut ch = if let Some(c) = front_ch {
        c
    } else if verse(word(t, at)) && single && !explicit {
        1
    } else {
        let (n, next) = read(t, at)?;
        at = next;
        n
    };
    if v.is_none() {
        let sep = word(t, at);
        let conjunction = join(sep);
        if sep == "to" && read(t, at + 1).is_some() {
            // "chapter three to five" is a chapter range, not verse two.
            return None;
        }
        at += usize::from(conjunction || article(sep));
        let marker = verse(word(t, at)) || matches!(word(t, at), ":" | ",");
        at += usize::from(marker);
        if let Some((num, next)) = read(t, at) {
            if conjunction && !marker && num == ch + 1 {
                return None;
            }
            v = Some(num);
            at = next;
            if verse(word(t, at)) {
                at += 1;
            }
        } else if marker || word(t, at).starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        } else if !explicit && front_ch.is_none() {
            if single && ch != 1 {
                v = Some(ch);
                ch = 1;
            } else if ch >= 100 && !book.chapters.iter().any(|c| c.label == ch.to_string()) {
                v = Some(ch % 100);
                ch /= 100;
            }
        }
    }
    let mut result = format!("{} {ch}", book.name);
    if let Some(first) = v {
        if first == 0 {
            return None;
        }
        result.push_str(&format!(":{first}"));
        if word(t, at) == "jusqu" && word(t, at + 1) == "à" {
            at += 1;
        }
        if matches!(
            word(t, at),
            "-" | "through" | "to" | "hasta" | "bis" | "tot" | "til" | "à"
        ) {
            at += 1;
            at += usize::from(verse(word(t, at)));
            let (last, next) = read(t, at)?;
            if last < first {
                return None;
            }
            result.push_str(&format!("-{last}"));
            at = next;
        }
    }
    if matches!(word(t, at), ":" | "," | "-") || word(t, at) == ";" && read(t, at + 1).is_some() {
        return None;
    }
    Some(result)
}

pub(super) fn find(edition: &Edition, raw: &str) -> Vec<Suggestion> {
    if raw.len() > 2048
        || raw.contains(['/', '\\', '{', '}'])
        || raw
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
    {
        return vec![];
    }
    let words = tokens(raw);
    if words.is_empty() || words.len() > 128 {
        return vec![];
    }
    let names = edition
        .books
        .iter()
        .map(|b| tokens(&b.name))
        .collect::<Vec<_>>();
    let mut out = Vec::<Suggestion>::new();
    let mut at = 0;
    while at < words.len() && out.len() < 8 {
        let start = at;
        at += 1;
        let mut best = None;
        let mut length = 0;
        for (index, name) in names.iter().enumerate() {
            if name.len() >= length && matches_name(name, &words[start..]) {
                best = (name.len() > length).then_some(index);
                length = name.len();
            }
        }
        at = at.max(start + length);
        let Some(index) = best else { continue };
        if start > 0
            && prefix(word(&words, start - 1)).is_some()
            && !matches!(
                psalm(word(&words, start)),
                "psalm" | "salmo" | "psaume" | "salme"
            )
        {
            // Do not change an unavailable numbered book into another one.
            continue;
        }
        let Some(title) = parse(&edition.books[index], &words, start, at) else {
            continue;
        };
        let Ok(rows) = edition.passage_indices(&title) else {
            continue;
        };
        // A sparse edition might contain both endpoints but omit an
        // intermediate verse. Never imply the missing text is included.
        if let Some((first, last)) = title
            .rsplit_once(':')
            .and_then(|(_, tail)| tail.split_once('-'))
        {
            let (Ok(first), Ok(last)) = (first.parse::<usize>(), last.parse::<usize>()) else {
                continue;
            };
            if last.checked_sub(first) != rows.len().checked_sub(1)
                || !rows.iter().enumerate().all(|(offset, &row)| {
                    edition.verses[row]
                        .0
                        .rsplit_once(':')
                        .and_then(|(_, n)| n.parse::<usize>().ok())
                        == Some(first + offset)
                })
            {
                continue;
            }
        }
        let rows: Vec<_> = rows.into_iter().collect();
        if !out.iter().any(|s| s.rows == rows) {
            out.push(Suggestion { title, rows });
        }
    }
    out
}
