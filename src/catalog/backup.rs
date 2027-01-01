//! Export the selected saved catalog only. Configuration comes from the
//! allowlisted migration snapshot, never the operator's profile directory.
use super::{Book, Context, Desk, Result, ResultPage, Window, ensure, store};
use crate::{
    V, home, json,
    show::{ext, local_file},
};
use anyhow::Context as _;
use async_zip::{Compression, ZipEntryBuilder, base::write::ZipFileWriter};
use futures::io::{AllowStdIo, AsyncWriteExt, BufWriter};
use std::{collections::HashSet, path::PathBuf, sync::Arc};

const LIMIT: u64 = 32 * 1024 * 1024;
const TOTAL: u64 = 2 * 1024 * 1024 * 1024;
fn sheet(name: &str, data: V) -> Result<(String, Vec<u8>)> {
    let bytes = serde_json::to_vec(&data)?;
    ensure!(bytes.len() as u64 <= LIMIT, "{name}.json exceeds 32 MiB");
    Ok((format!("{name}.json"), bytes))
}
fn config(b: &Book) -> Result<Vec<(String, Vec<u8>)>> {
    let mut refs = b.references()?;
    let mut synced = json!({"categories":b.categories});
    let mut projects = json!({"projects":{},"folders":{}});
    for key in ["projects", "folders"] {
        if refs[key].is_object() {
            projects[key] = refs[key].take();
        }
    }
    for key in [
        "effects",
        "actions",
        "variables",
        "globalTags",
        "actionTags",
        "mediaTags",
        "variableTags",
        "interactions",
    ] {
        if refs[key].is_object() {
            synced[key] = refs[key].take();
        }
    }
    // Connection identifiers belong to the source machine.
    for doc in synced["interactions"]
        .as_object_mut()
        .into_iter()
        .flat_map(|m| m.values_mut())
    {
        if let Some(m) = doc.as_object_mut() {
            m.retain(|key, _| matches!(key.as_str(), "name" | "inputs" | "options"));
        }
    }
    let mut entries = vec![];
    if let Some(report) = &b.migration {
        let mut extra: V = serde_json::from_slice(&store::bytes(
            &b.dir.join("portable.json"),
            128 * 1024 * 1024,
        )?)?;
        ensure!(extra.is_object(), "Invalid portable settings");
        for key in [
            "groups",
            "styles",
            "timers",
            "overlayCategories",
            "templateCategories",
            "customMetadata",
            "scriptureSettings",
        ] {
            if extra[key].is_object() {
                synced[key] = extra[key].take();
            }
        }
        if extra["projectTemplates"].is_object() {
            projects["projectTemplates"] = extra["projectTemplates"].take();
        }
        if extra["events"].is_object() {
            entries.push(sheet("EVENTS", extra["events"].take())?);
        }
        let mut stage = json!({});
        let mut themes = json!({});
        let mut left = 128 * 1024 * 1024u64;
        for (i, asset) in report.assets.iter().enumerate() {
            use super::migration::Kind;
            let dest = match asset.kind {
                Kind::Stage => &mut stage,
                Kind::Theme => &mut themes,
                _ => continue,
            };
            let raw = store::bytes(&b.dir.join(format!("item-{i}.json")), LIMIT.min(left))?;
            left -= raw.len() as u64;
            let doc: V = serde_json::from_slice(&raw)?;
            let key = asset.key.clone().unwrap_or_else(|| format!("gpui-{i}"));
            ensure!(
                doc.is_object() && dest.get(&key).is_none(),
                "Duplicate or invalid portable asset"
            );
            dest[&key] = doc;
        }
        for (kind, data) in [("STAGE", stage), ("THEMES", themes)] {
            if data.as_object().is_some_and(|m| !m.is_empty()) {
                entries.push(sheet(kind, data)?);
            }
        }
    }
    entries.extend([
        sheet("PROJECTS", projects)?,
        sheet("SYNCED_SETTINGS", synced)?,
    ]);
    for (title, k) in [("OVERLAYS", "overlays"), ("TEMPLATES", "templates")] {
        if refs[k].is_object() {
            entries.push(sheet(title, refs[k].take())?);
        }
    }
    Ok(entries)
}
fn zip_name(show: &str, n: usize) -> String {
    let label = show
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .take(70)
        .collect::<String>();
    format!("SHOWS/{:05}-{}.show", n + 1, label.trim())
}
pub(super) fn export(b: &Book, mut path: PathBuf) -> Result<PathBuf> {
    if path.extension().is_none() {
        path.set_extension("zip");
    }
    ensure!(
        path.is_absolute() && local_file(&path) && ext(&path) == "zip",
        "Choose a local .zip file"
    );
    ensure!(!path.try_exists()?, "Choose a new file for the backup");
    ensure!(
        (1..=50_000).contains(&b.entries.len()),
        "Choose a saved library with 1–50,000 shows"
    );
    let parent = path.parent().context("Invalid destination")?;
    let mut staging = tempfile::NamedTempFile::new_in(parent)?;
    let mut left = TOTAL;
    let mut ids = HashSet::new();
    futures::executor::block_on(async {
        let mut writer = ZipFileWriter::new(BufWriter::new(AllowStdIo::new(staging.as_file_mut())))
            .force_no_zip64();
        for (name, bytes) in config(b)? {
            left = left
                .checked_sub(bytes.len() as u64)
                .context("Backup exceeds 2 GiB")?;
            writer
                .write_entry_whole(
                    ZipEntryBuilder::new(name.into(), Compression::Deflate),
                    &bytes,
                )
                .await?;
        }
        for i in 0..b.entries.len() {
            let show = b
                .load(i)
                .with_context(|| format!("Cannot back up show {}", i + 1))?;
            ensure!(ids.insert(show.key.clone()), "Duplicate show ID");
            let data = show.export()?;
            ensure!(data.len() as u64 <= LIMIT, "Show {} exceeds 32 MiB", i + 1);
            left = left
                .checked_sub(data.len() as u64)
                .context("Backup exceeds 2 GiB")?;
            writer
                .write_entry_whole(
                    ZipEntryBuilder::new(zip_name(show.name(), i).into(), Compression::Deflate),
                    &data,
                )
                .await?;
        }
        writer.close().await?.flush().await?;
        Ok::<_, anyhow::Error>(())
    })?;
    staging.as_file().sync_all()?;
    staging
        .persist_noclobber(&path)
        .context("Backup could not be saved. Choose a new file.")?;
    Ok(path)
}
impl Desk {
    pub(super) fn save_catalog_zip(
        &mut self,
        b: Arc<Book>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default = format!(
            "FreeShow-library-{}.zip",
            chrono::Local::now().format("%Y-%m-%d-%H%M%S")
        );
        let request =
            cx.prompt_for_new_path(&dirs::document_dir().unwrap_or_else(home), Some(&default));
        cx.spawn_in(w, async move |this, cx| {
            let answer = request.await;
            let _ = this.update_in(cx, |d, w, cx| {
                if d.page != "Library"
                    || d.catalog.busy
                    || !d
                        .catalog
                        .book
                        .as_ref()
                        .is_some_and(|current| Arc::ptr_eq(current, &b))
                {
                    return;
                }
                match answer {
                    Ok(Ok(Some(path))) => {
                        d.catalog_worker(move || export(&b, path).map(ResultPage::Exported), w, cx)
                    }
                    Ok(Err(e)) => d.status = e.to_string(),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}
