//! Bounded RTF text and character formatting reader for Renewed Vision slides.
//! Never opens fields, embedded objects, linked resources or private metadata.
use super::{Budget, V, json};
use anyhow::{Context as _, Result, ensure};
use encoding_rs::{Encoding, WINDOWS_1252};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Style {
    bold: bool,
    italic: bool,
    under: bool,
    strike: bool,
    half_points: u16,
    ink: usize,
    align: &'static str,
}
impl Style {
    fn css(self, scale: f64, colors: &[[u8; 3]]) -> String {
        let size = if self.half_points == 0 {
            84.
        } else {
            (self.half_points as f64 * 0.5 * scale).clamp(6., 400.)
        };
        let [r, g, b] = if self.ink > 0 {
            colors.get(self.ink).copied().unwrap_or([255; 3])
        } else {
            [255; 3]
        };
        let mut css = format!("font-size:{size:.2}px;color:#{r:02x}{g:02x}{b:02x};");
        if self.bold {
            css.push_str("font-weight:bold;");
        }
        if self.italic {
            css.push_str("font-style:italic;");
        }
        css.push_str(match (self.under, self.strike) {
            (true, true) => "text-decoration:underline line-through;",
            (true, false) => "text-decoration:underline;",
            (false, true) => "text-decoration:line-through;",
            _ => "",
        });
        css
    }
}

#[derive(Clone, Copy)]
struct State {
    hidden: bool,
    skip: bool,
    colors: bool,
    uc: u8,
    style: Style,
    codec: &'static Encoding,
}
impl Default for State {
    fn default() -> Self {
        Self {
            hidden: false,
            skip: false,
            colors: false,
            uc: 1,
            style: Default::default(),
            codec: WINDOWS_1252,
        }
    }
}
#[derive(Default)]
struct Render {
    lines: Vec<V>,
    runs: Vec<V>,
    ansi: Vec<u8>,
    units: Vec<u16>,
    plain: String,
    colors: Vec<[u8; 3]>,
    align: &'static str,
}
impl Render {
    fn ansi(&mut self, codec: &'static Encoding) -> Result<()> {
        if !self.ansi.is_empty() {
            let text = codec
                .decode_without_bom_handling_and_without_replacement(&self.ansi)
                .context("Invalid characters for the RTF codepage")?;
            self.units.extend(text.encode_utf16());
            self.ansi.clear();
        }
        Ok(())
    }
    fn flush(&mut self, state: State, scale: f64, budget: &mut Budget) -> Result<()> {
        self.ansi(state.codec)?;
        if self.units.is_empty() {
            return Ok(());
        }
        let value = String::from_utf16(&self.units)?;
        self.units.clear();
        self.align = state.style.align;
        self.plain.push_str(&value);
        budget.run(value.len())?;
        self.runs
            .push(json!({"value":value,"style":state.style.css(scale,&self.colors)}));
        Ok(())
    }
    fn end_line(&mut self, budget: &mut Budget) -> Result<()> {
        budget.run(1)?;
        let align = if self.align.is_empty() {
            "center"
        } else {
            self.align
        };
        self.lines.push(
            json!({"align":format!("text-align:{align};"),"text":std::mem::take(&mut self.runs)}),
        );
        self.plain.push('\n');
        Ok(())
    }
}
pub(super) struct Text {
    pub lines: Vec<V>,
    pub plain: String,
}
pub(super) fn plain(text: &str, budget: &mut Budget) -> Result<Text> {
    let t = text
        .replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}'], "\n");
    let mut lines = Vec::new();
    for value in t.split('\n') {
        budget.run(value.len())?;
        lines.push(
            json!({"align":"","text":[{"value":value,"style":"font-size:84px;color:#ffffff;"}]}),
        );
    }
    Ok(Text { lines, plain: t })
}
fn codec(code: i32) -> Result<&'static Encoding> {
    Ok(match code {
        65001 => encoding_rs::UTF_8,
        10000 => encoding_rs::MACINTOSH,
        932 => encoding_rs::SHIFT_JIS,
        936 => encoding_rs::GBK,
        949 => encoding_rs::EUC_KR,
        950 => encoding_rs::BIG5,
        1250..=1258 => Encoding::for_label(format!("windows-{code}").as_bytes())
            .context("Unknown Windows RTF encoding")?,
        _ => anyhow::bail!("Unsupported RTF codepage {code}"),
    })
}
fn number(data: &[u8], i: &mut usize) -> Result<Option<i32>> {
    let start = *i;
    if data.get(*i) == Some(&b'-') {
        *i += 1;
    }
    let digits = *i;
    while data.get(*i).is_some_and(u8::is_ascii_digit) {
        *i += 1;
    }
    if digits == *i {
        *i = start;
        return Ok(None);
    }
    ensure!(*i - start <= 11, "Oversized RTF number");
    Ok(Some(std::str::from_utf8(&data[start..*i])?.parse()?))
}
pub(super) fn read(data: &[u8], scale: f64, budget: &mut Budget) -> Result<Text> {
    decode(data, scale, budget, false)
}
pub(super) fn decode(data: &[u8], scale: f64, budget: &mut Budget, easy: bool) -> Result<Text> {
    ensure!(data.len() <= 2 * 1024 * 1024, "Text item exceeds 2 MiB");
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    if !data.starts_with(b"{\\rtf") {
        return plain(std::str::from_utf8(data)?, budget);
    }
    let mut state = State::default();
    let mut stack = Vec::new();
    let mut out = Render::default();
    let mut color = [0u8; 3];
    let mut i = 0usize;
    let mut fallback = 0;
    while i < data.len() {
        let mut ch = data[i];
        i += 1;
        match ch {
            b'{' => {
                ensure!(stack.len() < 96, "Nested RTF exceeds 96 levels");
                stack.push(state);
                fallback = 0;
                continue;
            }
            b'}' => {
                let parent = stack.pop().context("Unexpected RTF closing group")?;
                if parent.style != state.style || parent.codec != state.codec || stack.is_empty() {
                    out.flush(state, scale, budget)?;
                }
                state = parent;
                fallback = 0;
                if stack.is_empty() {
                    ensure!(
                        data[i..].iter().all(|b| b.is_ascii_whitespace() || *b == 0),
                        "Unexpected data after RTF"
                    );
                    break;
                }
                continue;
            }
            b'\n' | b'\r' => continue,
            b'\\' => {
                ch = *data.get(i).context("Truncated RTF control")?;
                i += 1;
                if ch.is_ascii_alphabetic() {
                    let start = i - 1;
                    while data.get(i).is_some_and(u8::is_ascii_alphabetic) {
                        i += 1;
                    }
                    ensure!(i - start <= 64, "Overlong RTF control");
                    let word = &data[start..i];
                    let n = number(data, &mut i)?.unwrap_or(1);
                    if data.get(i) == Some(&b' ') {
                        i += 1;
                    }
                    if word == b"bin" {
                        let size = usize::try_from(n)?;
                        ensure!(size <= data.len() - i, "Truncated binary RTF payload");
                        i += size;
                        continue;
                    }
                    if easy && word.eq_ignore_ascii_case(b"sdslidemarker") {
                        out.plain.push('\u{e000}');
                        continue;
                    }
                    if state.skip {
                        continue;
                    }
                    if state.colors {
                        match word {
                            b"red" => color[0] = n.clamp(0, 255) as u8,
                            b"green" => color[1] = n.clamp(0, 255) as u8,
                            b"blue" => color[2] = n.clamp(0, 255) as u8,
                            _ => {}
                        }
                        continue;
                    }
                    let prior = state;
                    match word {
                        b"fonttbl" | b"stylesheet" | b"filetbl" | b"info" | b"generator"
                        | b"pict" | b"object" | b"objdata" | b"header" | b"footer" | b"fldinst"
                        | b"annotation" | b"footnote" | b"listtable" | b"listoverridetable"
                        | b"datastore" | b"xmlnstbl" | b"nonshppict" | b"shppict"
                        | b"themedata" | b"pntext" | b"private" => state.skip = true,
                        b"colortbl" => state.colors = true,
                        b"ansicpg" => state.codec = codec(n)?,
                        b"mac" => state.codec = encoding_rs::MACINTOSH,
                        b"uc" => state.uc = n.clamp(0, 32) as u8,
                        b"v" => state.hidden = n != 0,
                        b"plain" => {
                            state.style = Style {
                                align: state.style.align,
                                ..Default::default()
                            };
                            state.hidden = false;
                        }
                        b"pard" => state.style.align = "",
                        b"ql" => state.style.align = "left",
                        b"qr" => state.style.align = "right",
                        b"qc" => state.style.align = "center",
                        b"b" => state.style.bold = n != 0,
                        b"i" => state.style.italic = n != 0,
                        b"ul" => state.style.under = n != 0,
                        b"ulnone" => state.style.under = false,
                        b"strike" => state.style.strike = n != 0,
                        b"fs" => state.style.half_points = n.clamp(1, 1000) as u16,
                        b"cf" => state.style.ink = n.max(0) as usize,
                        _ if state.hidden => {}
                        b"line" | b"par" | b"page" => {
                            out.flush(state, scale, budget)?;
                            out.end_line(budget)?;
                        }
                        b"u" => {
                            ensure!((-32768..=65535).contains(&n), "Invalid RTF Unicode value");
                            out.ansi(state.codec)?;
                            if matches!(n, 10 | 13 | 8232 | 8233) {
                                out.flush(state, scale, budget)?;
                                out.end_line(budget)?;
                            } else {
                                out.units.push(n as u16);
                            }
                            fallback = state.uc;
                        }
                        b"tab" | b"bullet" | b"emdash" | b"endash" | b"lquote" | b"rquote"
                        | b"ldblquote" | b"rdblquote" => {
                            out.ansi(state.codec)?;
                            out.units.push(match word {
                                b"tab" => 9,
                                b"bullet" => 8226,
                                b"emdash" => 8212,
                                b"endash" => 8211,
                                b"lquote" => 8216,
                                b"rquote" => 8217,
                                b"ldblquote" => 8220,
                                _ => 8221,
                            });
                        }
                        _ => {}
                    }
                    if state.style != prior.style || state.codec != prior.codec {
                        out.flush(prior, scale, budget)?;
                    }
                    continue;
                }
                match ch {
                    b'*' => {
                        state.skip = true;
                        continue;
                    }
                    39 => {
                        let value = data.get(i..i + 2).context("Truncated RTF hex character")?;
                        ch = u8::from_str_radix(std::str::from_utf8(value)?, 16)?;
                        i += 2;
                    }
                    b'~' => ch = b' ',
                    b'_' => ch = b'-',
                    b'\n' | b'\r' => {
                        if !state.skip && !state.hidden && !state.colors {
                            out.flush(state, scale, budget)?;
                            out.end_line(budget)?;
                        }
                        continue;
                    }
                    b'\\' | b'{' | b'}' => {}
                    _ => continue,
                }
            }
            _ => {}
        }
        if state.skip || state.hidden {
            continue;
        }
        if state.colors {
            if ch == b';' {
                ensure!(out.colors.len() < 4096, "Excessive RTF color table");
                out.colors.push(color);
                color = [0; 3];
            }
            continue;
        }
        if fallback > 0 {
            fallback -= 1;
        } else {
            out.ansi.push(ch);
        }
    }
    ensure!(stack.is_empty(), "Truncated RTF group");
    if !out.runs.is_empty() || out.lines.is_empty() {
        out.end_line(budget)?;
    }
    out.plain.pop();
    Ok(Text {
        lines: out.lines,
        plain: out.plain,
    })
}
