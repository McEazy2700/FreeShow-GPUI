//! Number vocabulary imported from FreeShow. Resolve numbers only in a
//! possible reference, never by rewriting the user's query or captions.
use super::word;
use std::{collections::HashMap, sync::OnceLock};

fn dictionary() -> &'static HashMap<&'static str, u16> {
    static WORDS: OnceLock<HashMap<&'static str, u16>> = OnceLock::new();
    WORDS.get_or_init(|| {
        serde_json::from_str(include_str!("numbers.json")).expect("built-in vocabulary")
    })
}

pub(super) fn join(s: &str) -> bool {
    matches!(s, "and" | "et" | "y" | "und" | "e" | "en" | "og")
}

fn simple(w: &str) -> Option<u16> {
    match w {
        "due" => Some(2),
        "diez" => Some(10),
        "venti" => Some(20),
        "quaranta" => Some(40),
        "novanta" => Some(90),
        "tenth" => Some(10),
        "eleventh" => Some(11),
        "twelfth" => Some(12),
        "thirteenth" => Some(13),
        "fourteenth" => Some(14),
        "fifteenth" => Some(15),
        "sixteenth" => Some(16),
        "seventeenth" => Some(17),
        "eighteenth" => Some(18),
        "nineteenth" => Some(19),
        "twentieth" => Some(20),
        "thirtieth" => Some(30),
        _ => dictionary().get(w).copied(),
    }
}

pub(super) fn prefix(w: &str) -> Option<u16> {
    // "to Romans" and "en Juan" are prepositions in common speech.
    if matches!(w, "to" | "en" | "un" | "una" | "une" | "a") {
        return None;
    }
    if let Some(i) = ["i", "ii", "iii"].iter().position(|s| *s == w) {
        return Some(i as u16 + 1);
    }
    simple(w)
        .or_else(|| w.parse().ok())
        .filter(|v| (1..=3).contains(v))
}

fn compound(s: &str) -> Option<u16> {
    if s.len() > 48 {
        return None;
    }
    for (i, _) in s.char_indices().skip(1) {
        let (left, right) = s.split_at(i);
        let Some(a) = simple(left) else { continue };
        if (1..=9).contains(&a) {
            for connector in ["und", "en", "og"] {
                if let Some(b) = right.strip_prefix(connector).and_then(simple)
                    && b >= 20
                    && b < 100
                    && b % 10 == 0
                {
                    return Some(a + b);
                }
            }
            if simple(right) == Some(100) {
                return Some(a * 100);
            }
        }
        if (20..100).contains(&a)
            && a % 10 == 0
            && let Some(b @ 1..=9) = simple(right)
        {
            return Some(a + b);
        }
    }
    // Italian compounds drop the final vowel before uno and otto.
    for (stem, n) in [
        ("vent", 20),
        ("trent", 30),
        ("quarant", 40),
        ("cinquant", 50),
        ("sessant", 60),
        ("settant", 70),
        ("ottant", 80),
        ("novant", 90),
    ] {
        if let Some(tail) = s.strip_prefix(stem)
            && matches!(tail, "uno" | "otto")
        {
            return Some(n + simple(tail)?);
        }
    }
    None
}

fn part(t: &[String], i: usize) -> Option<(u16, usize)> {
    let word0 = word(t, i);
    if word0.as_bytes().first()?.is_ascii_digit() {
        return (word0.len() <= 4)
            .then(|| word0.parse::<u16>().ok())
            .flatten()
            .filter(|&n| n != 0)
            .map(|n| (n, i + 1));
    }
    let mut end = i + 1;
    let mut num = simple(word0).or_else(|| compound(word0))?;
    if matches!(word0, "quatre" | "soixante" | "dix" | "vingt" | "trente") {
        for count in (2..=4.min(t.len() - i)).rev() {
            if let Some(n) = simple(&t[i..i + count].join(" ")) {
                num = n;
                end = i + count;
                break;
            }
        }
    }
    if (20..100).contains(&num) && num % 10 == 0 {
        let unit = end + usize::from(join(word(t, end)));
        if let Some(n @ 1..=9) = simple(word(t, unit)) {
            return Some((num + n, unit + 1));
        }
    }
    Some((num, end))
}

pub(super) fn read(t: &[String], i: usize) -> Option<(u16, usize)> {
    let (mut n, mut end) = part(t, i)?;
    if n < 10 && simple(word(t, end)) == Some(100) {
        n *= 100;
        end += 1;
    }
    if (100..=900).contains(&n) && n % 100 == 0 && word(t, end - 1).chars().any(char::is_alphabetic)
    {
        let next = end + usize::from(join(word(t, end)));
        if let Some((rest, last)) = part(t, next)
            && rest < 100
        {
            return Some((n + rest, last));
        }
    }
    Some((n, end))
}
