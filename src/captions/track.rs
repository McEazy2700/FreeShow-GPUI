//! Local plain-text cues. Only the native file picker supplies a path.
//! Build non-overlapping spans once so loops and backward seeks are cheap.
use anyhow::{Context as _, Result, ensure};
use std::{collections::BTreeSet, io::Read, path::Path, sync::Arc};

const MAX_FILE: usize = 2 * 1024 * 1024;
const MAX_CUES: usize = 20_000;
pub(super) struct Cue {
    pub start: u64,
    pub end: u64,
    pub text: Arc<str>,
}
struct Span {
    at: u64,
    text: Option<Arc<str>>,
}
pub(super) struct Track {
    pub name: String,
    pub cues: Vec<Cue>,
    timeline: Vec<Span>,
}
fn stamp(s: &str, vtt: bool) -> Result<u64> {
    let (clock, f) = s.rsplit_once(['.', ',']).context("Missing milliseconds")?;
    let parse = |s: &str| -> Result<u64> {
        ensure!(
            !s.is_empty() && s.len() <= 3 && s.bytes().all(|b| b.is_ascii_digit()),
            "Expected timestamp digits"
        );
        Ok(s.parse()?)
    };
    let (left, ss) = clock.rsplit_once(':').context("Missing seconds")?;
    let (hour, mm) = if let Some((hh, mm)) = left.split_once(':') {
        (parse(hh)?, mm)
    } else {
        ensure!(vtt, "Missing hours");
        (0, left)
    };
    let (m, s, ms) = (parse(mm)?, parse(ss)?, parse(f)?);
    ensure!(
        hour < 168 && mm.len() == 2 && ss.len() == 2 && f.len() == 3 && m < 60 && s < 60,
        "Invalid timestamp"
    );
    Ok(((hour * 60 + m) * 60 + s) * 1000 + ms)
}
fn plain(line: &str) -> String {
    let mut rest = line;
    let mut output = String::new();
    while let Some((before, after)) = rest.split_once('<') {
        output.push_str(before);
        let Some((tag, tail)) = after.split_once('>') else {
            output.push('<');
            rest = after;
            break;
        };
        let key = tag
            .trim_start_matches('/')
            .split([' ', '.'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        match key.as_str() {
            "br" | "br/" => output.push('\n'),
            "v" | "b" | "i" | "u" | "s" | "c" | "lang" | "ruby" | "rt" | "font" => {}
            _ if tag.len() <= 20
                && tag.contains(':')
                && tag
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b":.".contains(&b)) => {}
            _ => {
                output.push('<');
                output.push_str(tag);
                output.push('>');
            }
        }
        rest = tail;
    }
    output.push_str(rest);
    output
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}
pub(super) fn validate(text: &str) -> Result<()> {
    ensure!(
        !text.trim().is_empty()
            && text.len() <= 2048
            && text.chars().count() <= 512
            && text.lines().count() <= 6,
        "Use 1 to 512 characters and up to six lines"
    );
    ensure!(
        text.chars().all(|c| c == '\n' || !c.is_control()),
        "Invalid control character"
    );
    Ok(())
}
fn cue(lines: &[&str], vtt: bool) -> Result<Cue> {
    let n = usize::from(!lines[0].contains("-->"));
    let (start, end) = lines
        .get(n)
        .and_then(|v| v.split_once("-->"))
        .context("Expected a cue time range")?;
    let start = stamp(start.trim(), vtt)?;
    let end = stamp(
        end.split_whitespace().next().context("Missing end time")?,
        vtt,
    )?;
    ensure!(end > start, "Cue end must follow its start");
    let body = &lines[n + 1..];
    ensure!(
        body.len() <= 6 && body.iter().all(|s| s.len() <= 4096 && !s.contains("-->")),
        "Oversized or unseparated cue"
    );
    let text = body
        .iter()
        .map(|s| plain(s.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    validate(&text)?;
    Ok(Cue {
        start,
        end,
        text: Arc::from(text.trim()),
    })
}

impl Track {
    pub fn open(path: &Path) -> Result<Self> {
        let ext = crate::show::ext(path);
        ensure!(
            path.is_absolute()
                && crate::show::local_file(path)
                && matches!(ext.as_str(), "srt" | "vtt"),
            "Choose a local .srt or .vtt file"
        );
        let meta = path
            .symlink_metadata()
            .context("Cannot inspect subtitle file")?;
        ensure!(
            meta.is_file() && !meta.is_symlink() && meta.len() <= MAX_FILE as u64,
            "Choose a regular subtitle file up to 2 MiB"
        );
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & 0x400 == 0,
                "Choose a local file without a reparse point"
            );
        }
        let mut data = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_FILE as u64 + 1)
            .read_to_end(&mut data)?;
        let mut track = Self::parse(&data, ext == "vtt")?;
        track.name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .take(180)
            .collect();
        Ok(track)
    }
    pub fn parse(data: &[u8], vtt: bool) -> Result<Self> {
        ensure!(data.len() <= MAX_FILE, "Use a sidecar no larger than 2 MiB");
        let text = std::str::from_utf8(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data))
            .context("Use UTF-8 subtitles")?
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\t', " ");
        let mut lines = text.lines().peekable();
        if vtt {
            let title = lines.next().unwrap_or_default().trim();
            ensure!(
                title == "WEBVTT" || title.starts_with("WEBVTT "),
                "Missing WEBVTT header"
            );
            for l in lines.by_ref() {
                if l.trim().is_empty() {
                    break;
                }
                ensure!(
                    !l.contains("-->") && !l.starts_with("X-TIMESTAMP-MAP"),
                    "Expected file-relative WebVTT with a blank header separator"
                );
            }
        }
        let mut cues = Vec::new();
        while let Some(line) = lines.next() {
            if line.trim().is_empty() {
                continue;
            }
            let mut block = vec![line];
            let skip = vtt
                && (matches!(line.trim(), "NOTE" | "STYLE" | "REGION")
                    || line.starts_with("NOTE "));
            for l in lines.by_ref() {
                if l.trim().is_empty() {
                    break;
                }
                if !skip {
                    ensure!(block.len() < 8, "Too many lines in a subtitle cue");
                    block.push(l);
                }
            }
            if skip {
                continue;
            }
            ensure!(cues.len() < MAX_CUES, "Too many subtitle cues");
            cues.push(
                cue(&block, vtt)
                    .with_context(|| format!("Invalid subtitle cue {}", cues.len() + 1))?,
            );
        }
        ensure!(!cues.is_empty(), "No subtitle cues");
        cues.sort_by_key(|c| c.start);
        let mut events = Vec::with_capacity(cues.len() * 2);
        for (i, c) in cues.iter().enumerate() {
            events.push((c.start, true, i));
            events.push((c.end, false, i));
        }
        events.sort_unstable();
        let mut active = BTreeSet::new();
        let mut timeline = Vec::new();
        let mut total = 0usize;
        for (i, &(at, begin, index)) in events.iter().enumerate() {
            if begin {
                active.insert(index);
            } else {
                active.remove(&index);
            }
            if events.get(i + 1).is_some_and(|e| e.0 == at) {
                continue;
            }
            ensure!(active.len() <= 4, "At most four overlapping cues");
            let text = match active.len() {
                0 => None,
                1 => active.first().map(|i| cues[*i].text.clone()),
                _ => {
                    let merged = active
                        .iter()
                        .map(|i| cues[*i].text.as_ref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    total += merged.len();
                    ensure!(
                        total <= 8 * 1024 * 1024
                            && merged.len() <= 4096
                            && merged.lines().count() <= 8,
                        "Too much overlapping subtitle text"
                    );
                    Some(Arc::from(merged))
                }
            };
            timeline.push(Span { at, text });
        }
        Ok(Self {
            name: String::new(),
            cues,
            timeline,
        })
    }
    pub fn at(&self, position_ms: u64, delay_ms: i32) -> Option<Arc<str>> {
        let t = position_ms.checked_add_signed(-i64::from(delay_ms))?;
        let i = self
            .timeline
            .partition_point(|span| span.at <= t)
            .checked_sub(1)?;
        self.timeline[i].text.clone()
    }
}
