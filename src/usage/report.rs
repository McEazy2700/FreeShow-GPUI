use super::{
    model::{self, Entry, History, LIMIT, Rows},
    storage::{self, local},
};
use crate::V;
use anyhow::{Context as _, Result, ensure};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Format {
    Json,
    Csv,
    Totals,
}
impl Format {
    pub fn extension(self) -> &'static str {
        if self == Self::Json { "json" } else { "csv" }
    }
    pub(super) fn bytes(self, rows: &[Arc<Entry>]) -> Result<Vec<u8>> {
        ensure!(
            !rows.is_empty() && rows.len() <= LIMIT,
            "No matching entries"
        );
        if self == Self::Json {
            #[derive(serde::Serialize)]
            struct Log<'a> {
                all: &'a [Arc<Entry>],
            }
            return Ok(serde_json::to_vec_pretty(&Log { all: rows })?);
        }
        let mut out = String::from("\u{feff}");
        let summary = self == Self::Totals;
        out.push_str(if summary {
            "Uses,Last presented"
        } else {
            "Date,Time"
        });
        out.push_str(
            ",Show,Song title,Author,Artist,Composer,CCLI,Copyright,Publisher,Year,Number,Key\r\n",
        );
        let data = if summary {
            model::summary(rows)
        } else {
            rows.iter().map(|e| (e.clone(), 1)).collect()
        };
        for (e, count) in data {
            let at = e.local_time();
            if summary {
                out.push_str(&format!("{count},{}", at.format("%F %T %:z")));
            } else {
                out.push_str(&at.format("%F,%T %:z").to_string());
            }
            for value in [
                &e.name as &str,
                e.field("title"),
                e.field("author"),
                e.field("artist"),
                e.field("composer"),
                e.field("CCLI"),
                e.field("copyright"),
                e.field("publisher"),
                e.field("year"),
                e.field("number"),
                e.field("key"),
            ] {
                out.push_str(",\"");
                if value
                    .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
                    .starts_with(['=', '+', '-', '@'])
                {
                    out.push('\'');
                }
                out.push_str(&value.replace('"', "\"\""));
                out.push('"');
            }
            out.push_str("\r\n");
        }
        Ok(out.into_bytes())
    }
    pub(super) fn export(self, rows: &[Arc<Entry>], mut path: PathBuf) -> Result<()> {
        if path.extension().is_none() {
            path.set_extension(self.extension());
        }
        ensure!(
            path.extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case(self.extension())),
            "Use the suggested extension"
        );
        local(&path)?;
        let mut pending =
            tempfile::NamedTempFile::new_in(path.parent().context("Choose a local folder")?)?;
        pending.write_all(&self.bytes(rows)?)?;
        pending.as_file().sync_all()?;
        pending
            .persist_noclobber(&path)
            .context("Choose a new file name")?;
        Ok(())
    }
}

pub(super) fn import(path: &Path) -> Result<Rows> {
    ensure!(
        path.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("json")),
        "Choose a usage JSON file"
    );
    let b = storage::read(path)?;
    let data: V = serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b))?;
    let entries = data["all"].as_array().context("Missing usage entries")?;
    ensure!(
        (1..=LIMIT).contains(&entries.len()),
        "Expected 1–1,500 entries"
    );
    let mut history = History::default();
    for v in entries {
        let name = v["name"].as_str().context("Missing show name")?;
        let time = v["time"].as_i64().context("Invalid usage timestamp")?;
        ensure!(
            v["metadata"].is_null() || v["metadata"].is_object(),
            "Invalid song metadata"
        );
        let row = Entry::from_fields(name, &v["metadata"], time).context("Invalid show name")?;
        history.add(Arc::new(row));
    }
    history.check()?;
    Ok(history.all)
}
