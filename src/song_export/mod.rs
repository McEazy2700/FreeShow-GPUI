//! Song interchange uses a snapshot of the active arrangement. Never export
//! presenter notes, scripts, input metadata, paths, hidden boxes or widgets.
mod opensong;
#[cfg(test)]
mod tests;

use crate::{
    Cue, Desk, Layer, Show, chords,
    show::{ext, local_file},
};
use anyhow::{Context as _, Result, ensure};
use gpui::Context;
use serde_json::Value;
use std::{io::Write, path::PathBuf, sync::Arc};

const TEXT_LIMIT: usize = 4 * 1024 * 1024;
const XML_LIMIT: usize = 8 * 1024 * 1024;
const MAX_LINES: usize = 100_000;
const MAX_COLUMN: usize = 65536;

pub(crate) fn reserved_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].into_iter().any(|prefix| {
        stem.strip_prefix(prefix)
            .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Format {
    Lyrics,
    Text,
    ChordPro,
    OpenSong,
}
impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Lyrics | Self::Text => "txt",
            Self::ChordPro => "cho",
            Self::OpenSong => "xml",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Lyrics => "plain lyrics",
            Self::Text => "text with chords",
            Self::ChordPro => "ChordPro",
            Self::OpenSong => "OpenSong",
        }
    }
    fn suggested(self, title: &str) -> String {
        let name: String = title
            .chars()
            .take(50)
            .map(|ch| {
                if ch.is_control() || "/\\:?\"<>|*".contains(ch) {
                    '_'
                } else {
                    ch
                }
            })
            .collect();
        let name = name.trim_matches([' ', '.']);
        let reserved = reserved_name(name);
        let name = if reserved || name.is_empty() {
            "Song"
        } else {
            name
        };
        let suffix = if self == Self::Text { " - chords" } else { "" };
        format!("{name}{suffix}.{}", self.extension())
    }
    fn destination(self, mut path: PathBuf) -> Result<PathBuf> {
        ensure!(
            path.is_absolute() && local_file(&path),
            "Choose an absolute local path"
        );
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("Choose a file name")?;
        ensure!(
            !filename.contains([':', '\\'])
                && !reserved_name(filename)
                && !filename.ends_with([' ', '.'])
                && !filename.chars().any(char::is_control),
            "Invalid export file name"
        );
        if path.extension().is_none() {
            path.set_extension(self.extension());
        }
        let extension = ext(&path);
        ensure!(
            extension == self.extension()
                || self == Self::OpenSong && extension == "opensong"
                || self == Self::ChordPro
                    && matches!(extension.as_str(), "chordpro" | "chopro" | "crd" | "chord"),
            "Choose a .{} file for {}",
            self.extension(),
            self.label()
        );
        Ok(path)
    }
    fn write(self, show: &Show, chosen: PathBuf) -> Result<String> {
        let path = self.destination(chosen)?;
        let body = render(show, self)?;
        let dir = path.parent().context("Missing export directory")?;
        // Avoid replacing the original or an existing sibling when the
        // chooser omitted an extension. Publish only a complete file.
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(body.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist_noclobber(&path)
            .map_err(|e| e.error)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    anyhow::anyhow!("File already exists. Choose a new name.")
                } else {
                    e.into()
                }
            })?;
        Ok(format!("Exported {} • {}", self.label(), path.display()))
    }
}

// Also used by the chord editor with a private snapshot of uncommitted edits.
impl Desk {
    pub(crate) fn choose_song_export(
        &self,
        show: Arc<Show>,
        format: Format,
        cx: &mut Context<Self>,
    ) {
        let dir = dirs::document_dir().unwrap_or_else(crate::home);
        let ask = cx.prompt_for_new_path(&dir, Some(&format.suggested(show.name())));
        let worker = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let status = match ask.await {
                Ok(Ok(Some(path))) => worker
                    .spawn(async move { format.write(&show, path) })
                    .await
                    .unwrap_or_else(|error| format!("Export failed • {error:#}")),
                Ok(Err(error)) => error.to_string(),
                _ => return,
            };
            let _ = this.update(cx, |d, cx| {
                d.status = status;
                cx.notify();
            });
        })
        .detach();
    }
}

fn metadata(show: &Show, key: &str) -> String {
    match &show.data["meta"][key] {
        Value::String(value) => value.trim().to_owned(),
        Value::Number(value) => value.to_string(),
        _ => String::new(),
    }
}

fn visible<'a>(show: &'a Show, cue: &'a Cue) -> impl Iterator<Item = &'a Layer> {
    cue.layers.iter().filter(move |layer| {
        if cue.disabled
            || !layer.editable
            || layer.widget.is_some()
            || layer.image.is_some()
            || layer.camera.is_some()
            || layer.panel.as_ref().is_some_and(|p| p.opacity <= 0.)
        {
            return false;
        }
        let item = &show.data["slides"][&cue.id]["items"][layer.item];
        matches!(item["type"].as_str(), None | Some("" | "text"))
            && item["private"] != true
            && item["src"].as_str().is_none_or(str::is_empty)
            && (!layer.text.trim().is_empty() || layer.chords.is_some())
    })
}

fn check(text: &str, limit: usize) -> Result<()> {
    ensure!(
        text.len() <= limit,
        "Song exceeds the {} MiB import limit",
        limit / 1024 / 1024
    );
    ensure!(
        !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t')),
        "Unsupported control character in song text"
    );
    Ok(())
}

// Preserve annotations beyond the last lyric, as in FreeShow's TXT export.
// Never allocate according to unchecked offsets from an imported document.
fn inline(layer: &Layer, format: Format) -> Result<String> {
    check(&layer.text, TEXT_LIMIT)?;
    if format == Format::Lyrics {
        return Ok(layer.text.clone());
    }
    let mut padded = String::new();
    let mut size = 0usize;
    for (i, text) in layer.text.split('\n').enumerate() {
        if i > 0 {
            padded.push('\n');
        }
        padded.push_str(text);
        let marks = layer.chords.as_ref().map_or(&[][..], |s| s.marks(i));
        if let Some(last) = marks.last() {
            ensure!(
                last.pos <= MAX_COLUMN,
                "Chord position exceeds 65536 columns"
            );
            let n = last.pos.saturating_sub(text.encode_utf16().count());
            padded.extend(std::iter::repeat_n(' ', n));
        }
        for mark in marks {
            check(&mark.key, TEXT_LIMIT)?;
            size += mark.key.len() + 2;
            ensure!(size <= TEXT_LIMIT, "Too many chord annotations");
        }
        ensure!(padded.len() + size <= TEXT_LIMIT, "Too much song text");
    }
    Ok(chords::encode(&padded, layer.chords.as_deref()))
}
fn directive(text: &str) -> String {
    text.replace(['{', '}', '\n', '\r'], " ")
}
fn chord_header(show: &Show) -> Result<String> {
    let mut output = format!("{{title: {}}}\n", directive(show.name()));
    for k in [
        "key",
        "artist",
        "composer",
        "author",
        "copyright",
        "year",
        "tempo",
        "capo",
        "CCLI",
        "number",
        "publisher",
    ] {
        let value = metadata(show, k);
        if !value.is_empty() {
            let key = if k == "publisher" { "subtitle" } else { k };
            output.push_str(&format!("{{{key}: {}}}\n", directive(&value)));
        }
    }
    check(&output, TEXT_LIMIT)?;
    Ok(output)
}

pub(crate) fn render(show: &Show, format: Format) -> Result<String> {
    if format == Format::OpenSong {
        return opensong::render(show);
    }
    let pro = format == Format::ChordPro;
    let mut output = if pro {
        chord_header(show)?
    } else {
        String::new()
    };
    let mut lines = 0;
    let mut previous = None;
    for cue in show.cues.iter().filter(|cue| !cue.disabled) {
        let mut page = String::new();
        for layer in visible(show, cue) {
            let body = inline(layer, format)?;
            for line in body.split('\n') {
                if line.trim().is_empty() {
                    continue;
                }
                lines += 1;
                ensure!(lines <= MAX_LINES, "Too many lyric lines");
                let trimmed = line.trim_start();
                if pro && trimmed.starts_with(['#', '{']) {
                    page.push_str(&line[..line.len() - trimmed.len()]);
                    page.push('\\');
                    page.push_str(trimmed);
                } else {
                    if format == Format::Lyrics
                        && trimmed.starts_with('[')
                        && trimmed.trim_end().ends_with(']')
                    {
                        anyhow::bail!(
                            "Bracket-only lyrics look like a text section. Use ChordPro."
                        );
                    }
                    page.push_str(line);
                }
                page.push('\n');
                ensure!(page.len() <= TEXT_LIMIT, "Song text exceeds 4 MiB");
            }
        }
        if page.is_empty() {
            continue;
        }
        let group = cue.group.trim();
        ensure!(group.len() <= 256, "Section name too long");
        if !output.is_empty() {
            output.push('\n');
        }
        if pro {
            let kind = match group.to_ascii_lowercase().split_whitespace().next() {
                Some("chorus" | "c") => "chorus",
                Some("bridge" | "b") => "bridge",
                _ => "verse",
            };
            let label = directive(group);
            output.push_str(&format!(
                "{{start_of_{kind}: {label}}}\n{page}{{end_of_{kind}}}\n"
            ));
        } else {
            if previous != Some(cue.index) {
                let label = group.replace(['[', ']', '\r', '\n'], " ");
                output.push_str(&format!(
                    "[{}]\n",
                    if label.trim().is_empty() {
                        "Verse"
                    } else {
                        label.trim()
                    }
                ));
            }
            output.push_str(&page);
        }
        previous = Some(cue.index);
        ensure!(output.len() <= TEXT_LIMIT, "Song text exceeds 4 MiB");
    }
    ensure!(lines > 0, "The active arrangement has no enabled lyrics");
    check(&output, TEXT_LIMIT)?;
    Ok(output)
}
