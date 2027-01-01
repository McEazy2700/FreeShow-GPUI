//! Songbook sources are converted one song at a time into the existing
//! reviewable catalog. Opening a database never replaces or starts a service.
mod database;
mod portable;
pub(crate) mod songbeamer;
#[cfg(test)]
mod tests;
mod xml;
use super::{Book, Context, Desk, ResultPage, Window, migration, root, store};
use crate::{
    Show,
    show::{ext, id, string},
    text::song_import::{Words, heading, labelled, openlp},
};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value as V, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
pub(crate) use xml::{single, single_xml};

const MAX_SONGS: usize = 30_000;
const MAX_BYTES: u64 = 512 * 1024 * 1024;
struct Sink {
    book: Book,
    budget: usize,
    deadline: Instant,
}
impl Sink {
    fn push(&mut self, format: &str, value: Result<Show>) -> Result<()> {
        let n = self.book.entries.len() + self.book.skipped;
        ensure!(
            n < MAX_SONGS && self.deadline > Instant::now(),
            "Songbook exceeds 30,000 songs or time limit"
        );
        let mut s = match value {
            Ok(s) => s,
            Err(e) => {
                self.book.skipped += 1;
                if self.book.warnings.len() < 16 {
                    self.book.warnings.push(format!(
                        "{format} record {} skipped • {}",
                        n + 1,
                        e.to_string().chars().take(150).collect::<String>()
                    ));
                }
                return Ok(());
            }
        };
        s.data["category"] = json!(self.book.new_category(format)?);
        ensure!(
            self.book.categories.len() <= 512,
            "Too many songbook categories"
        );
        let bytes = s.export()?;
        ensure!(
            bytes.len() <= 8 * 1024 * 1024,
            "Converted song exceeds 8 MiB"
        );
        self.budget = self
            .budget
            .checked_sub(bytes.len())
            .context("Converted songbooks exceed 1 GiB")?;
        let token = id();
        fs::write(self.book.dir.join(format!("{token}.show")), bytes)?;
        self.book.entries.push(store::Entry::from_show(&s, token));
        Ok(())
    }
}
fn stage(root: &Path, paths: &[PathBuf]) -> Result<migration::Prepared> {
    ensure!(
        (1..=128).contains(&paths.len()),
        "Choose 1–128 local songbook files"
    );
    let mut size = 0;
    for p in paths {
        let len = store::regular(p)?.len();
        ensure!(len <= MAX_BYTES, "Songbook file exceeds 512 MiB");
        size += len;
        ensure!(size <= MAX_BYTES, "Select up to 512 MiB at a time");
    }
    fs::create_dir_all(root)?;
    let stage = tempfile::Builder::new()
        .prefix("songbooks-")
        .tempdir_in(root)?;
    let mut out = Sink {
        book: Book::create(stage.path(), "Imported songbook")?,
        deadline: Instant::now() + Duration::from_secs(180),
        budget: 1024 * 1024 * 1024,
    };
    let mut db = vec![];
    for p in paths {
        match ext(p).as_str() {
            "db" | "sqlite" | "sqlite3" | "sps" => db.push(p.as_path()),
            "vpc" | "json" => portable::videopsalm(&mut out, p)?,
            "zip" => futures::executor::block_on(portable::archive(&mut out, p, false))?,
            "xml" | "ssc" | "qsp" => xml::import(&mut out, p)?,
            "mdb" => anyhow::bail!("Access .mdb is unsupported • export MediaShout 5 .ssc or XML"),
            "sng" => out.push("SongBeamer", songbeamer::read(p))?,
            "txt" => {
                let name = p.file_stem().unwrap_or_default().to_string_lossy();
                let raw = crate::text::read(p, 2)?;
                ensure!(!raw.contains('\0'), "Expected UTF-8 or UTF-16 text");
                out.push("Lyrics", labelled(&raw, &name, "text", json!({}), ""))?;
            }
            _ => anyhow::bail!(
                "Choose songbook XML, .ssc, .qsp, .db, .sqlite, .sps, .vpc, .json, .sng, .txt or a database ZIP"
            ),
        }
    }
    if !db.is_empty() {
        database::import(&mut out, &db, stage.path())?;
    }
    let mut book = out.book;
    ensure!(
        !book.entries.is_empty(),
        "No supported songs found • {}",
        book.warnings
            .first()
            .map_or("Check the selected files", String::as_str)
    );
    let format = if book.categories.len() == 1 {
        string(&book.categories.values().next().unwrap()["name"])
    } else {
        "Mixed"
    };
    book.name = format!("{format} songbook");
    book.source = paths[0].clone();
    book.entries.sort_by_cached_key(|s| s.title.to_lowercase());
    let mut report = migration::Report::default();
    report.notes.push(
        "Lyrics and metadata only. Source media, visual styles and automation are not activated."
            .into(),
    );
    book.migration = Some(report);
    Ok(migration::Prepared {
        _stage: stage,
        book,
    })
}

impl Desk {
    pub(crate) fn import_songbooks(
        &mut self,
        paths: Vec<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.catalog.busy || self.catalog.migration.pending.is_some() {
            self.status = "Finish the current library operation first".into();
            cx.notify();
            return;
        }
        if self.page == "Edit"
            && self.editor.changed(self.show(), cx)
            && let Err(e) = self.execute(crate::Cmd::Apply, w, cx)
        {
            self.status = e.to_string();
            cx.notify();
            return;
        }
        if !self.catalog.initialized {
            self.catalog_init(w, cx);
        }
        self.page = "Library";
        self.drawer = "";
        self.status = "Reading songbook copies…".into();
        self.catalog_worker(
            move || stage(&root(), &paths).map(ResultPage::Review),
            w,
            cx,
        );
        self.sync(cx);
    }
}
