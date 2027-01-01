//! Static, editable PowerPoint export. Build a new package from an allowlist
//! of drawing properties. Source project JSON and speaker notes never enter it.
use crate::show::{Cue, Layer, Show, css, string};
use anyhow::{Context, Result, ensure};
use async_zip::{Compression, ZipEntryBuilder, base::write::ZipFileWriter};
use futures::io::{AllowStdIo, AsyncWriteExt, BufWriter};
use serde_json::Value as V;
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    path::{Path, PathBuf},
};
mod chart;
mod drawing;
mod parts;
mod pictures;
mod rotation;
mod table;
#[cfg(test)]
mod tests;
mod workbook;

const MIB: usize = 1024 * 1024;
const XML_LIMIT: usize = 4 * MIB;
const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const TREE: &str = r#"<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;

fn check_size(xml: &str) -> Result<()> {
    ensure!(
        xml.len() <= XML_LIMIT,
        "PowerPoint slide XML exceeds 4 MiB. Split the slide."
    );
    Ok(())
}
fn escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&apos;"),
            '\r' => output.push_str("&#13;"),
            '\n' | '\t' => output.push(c),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => output.push('�'),
            c => output.push(c),
        }
    }
    output
}

/// 12,192,000 × 6,858,000 EMU widescreen. Each design pixel is half a point.
fn emu(v: f32) -> i64 {
    (v * 6350.).round() as i64
}
fn xfrm(bounds: [f32; 4]) -> String {
    let [x, y, w, h] = bounds.map(emu);
    format!(r#"<a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/>"#)
}

struct Work {
    left: usize,
    warnings: BTreeMap<&'static str, usize>,
}
impl Work {
    fn spend(&mut self, n: usize) -> Result<()> {
        self.left = self
            .left
            .checked_sub(n)
            .context("PowerPoint drawing complexity limit exceeded")?;
        Ok(())
    }
    fn warn(&mut self, what: &'static str) {
        *self.warnings.entry(what).or_default() += 1;
    }
}

struct Deck<'a> {
    zip: ZipFileWriter<BufWriter<AllowStdIo<&'a mut File>>>,
    remaining: usize,
    xml_remaining: usize,
    pixels: u64,
    input_bytes: u64,
    images: HashMap<PathBuf, Option<pictures::Image>>,
    media_count: usize,
    chart_count: usize,
    work: Work,
}

impl Deck<'_> {
    async fn entry(&mut self, name: String, data: &[u8], compression: Compression) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(data.len())
            .context("PowerPoint export exceeds 180 MiB before compression")?;
        self.zip
            .write_entry_whole(ZipEntryBuilder::new(name.into(), compression), data)
            .await?;
        Ok(())
    }
    async fn xml(&mut self, name: impl Into<String>, data: &str) -> Result<()> {
        check_size(data)?;
        self.xml_remaining = self
            .xml_remaining
            .checked_sub(data.len())
            .context("PowerPoint XML exceeds 120 MiB")?;
        self.entry(name.into(), data.as_bytes(), Compression::Deflate)
            .await
    }
}

pub(crate) fn write(show: &Show, path: &Path) -> Result<String> {
    let count = show.cues.iter().filter(|c| !c.disabled).count();
    ensure!(
        (1..=1000).contains(&count),
        "PowerPoint requires 1 to 1,000 enabled slides"
    );
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut stage = tempfile::NamedTempFile::new_in(folder)?;
    let warnings = futures::executor::block_on(async {
        let mut deck = Deck {
            zip: ZipFileWriter::new(BufWriter::new(AllowStdIo::new(stage.as_file_mut())))
                .force_no_zip64(),
            remaining: 180 * MIB,
            xml_remaining: 120 * MIB,
            pixels: 80_000_000,
            input_bytes: 256 * MIB as u64,
            images: HashMap::new(),
            media_count: 0,
            chart_count: 0,
            work: Work {
                left: 80_000,
                warnings: BTreeMap::new(),
            },
        };
        for (i, cue) in show.cues.iter().filter(|c| !c.disabled).enumerate() {
            deck.slide(show, cue, i + 1, path)
                .await
                .with_context(|| format!("PowerPoint slide {}", i + 1))?;
        }
        // OPC parts may occur in any order. Only declare charts and data
        // sheets that were actually emitted, after validation and filtering.
        deck.structure(count).await?;
        deck.zip.close().await?.flush().await?;
        Ok::<_, anyhow::Error>(deck.work.warnings)
    })?;
    ensure!(
        stage.as_file().metadata()?.len() <= 192 * MIB as u64,
        "PowerPoint archive exceeds 192 MiB"
    );
    stage.as_file().sync_all()?;
    stage.persist(path)?;
    let mut result = format!("Exported {count} PowerPoint slides");
    if !warnings.is_empty() {
        result.push_str(" • Review ");
        result.push_str(
            &warnings
                .into_iter()
                .map(|(label, n)| format!("{label} ({n})"))
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    Ok(result)
}
