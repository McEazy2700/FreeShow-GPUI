//! This testable adapter lives inside catalog::migration so the S3 panel never
//! needs access to migration internals or a way to install a project.
use super::{Book, Prepared, root, store};
use crate::{Cmd, Desk, show::ext};
use anyhow::{Result, ensure};
use gpui::{Context, Window};
use std::{io::Write, path::Path};

pub(crate) struct Review(Prepared);
impl Review {
    pub(crate) fn summary(&self) -> String {
        let book = &self.0.book;
        let private = book.migration.as_ref().map_or(0, |r| r.private);
        format!(
            "{} shows · {} private · {} projects · {} skipped",
            book.entries.len(),
            private,
            book.plans.len(),
            book.skipped
        )
    }
    pub(crate) fn uploaded_file(path: &Path, limit: u64) -> Result<Vec<u8>> {
        ensure!(
            path.is_absolute() && ext(path) == "zip",
            "Choose a local backup ZIP"
        );
        store::bytes(path, limit)
            .map_err(|_| anyhow::anyhow!("Choose a regular local ZIP no larger than 64 MiB"))
    }
    pub(crate) fn inspect(bytes: &[u8], label: &str) -> Result<Self> {
        Self::stage(&root(), bytes, label)
    }
    fn stage(root: &Path, bytes: &[u8], label: &str) -> Result<Self> {
        let mut file = tempfile::Builder::new()
            .prefix("freeshow-")
            .suffix(".zip")
            .tempfile()?;
        file.write_all(bytes)?;
        file.flush()?;
        let mut review = Prepared::inspect(root, file.path())?;
        ensure!(
            !review.book.entries.is_empty(),
            "No readable FreeShow shows"
        );
        // Never persist a temporary path or S3 location in the library.
        review.book.source = label.into();
        review.book.name = format!("FreeShow · {}", label.trim_end_matches(".zip"));
        Ok(Self(review))
    }
}
impl Desk {
    pub(crate) fn s3_review(
        &mut self,
        review: Review,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.page == "S3"
                && !self.locked
                && !self.catalog.busy
                && self.catalog.migration.pending.is_none(),
            "Finish any existing Library review first"
        );
        if !self.catalog.initialized {
            let sources = Book::list(&root())?;
            self.catalog_init(w, cx);
            self.catalog.sources = sources;
        }
        self.migration_review(review.0, w, cx);
        self.handle(Cmd::Page("Library"), w, cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Review;
    use async_zip::{Compression, ZipEntryBuilder, base::write::ZipFileWriter};
    #[test]
    fn transferred_backup_is_only_a_discardable_review() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("catalog");
        let data = futures::executor::block_on(async {
            let mut zip = ZipFileWriter::new(Vec::new());
            let show = crate::Show::new("Team welcome", &[("Welcome", "Opening")]);
            zip.write_entry_whole(
                ZipEntryBuilder::new("SHOWS/Welcome.show".into(), Compression::Deflate),
                &show.export().unwrap(),
            )
            .await
            .unwrap();
            zip.close().await.unwrap()
        });
        let review = Review::stage(&root, &data, "previous.zip").unwrap();
        assert_eq!(review.0.book.entries.len(), 1);
        assert_eq!(review.0.book.source, std::path::Path::new("previous.zip"));
        assert!(super::Book::list(&root).unwrap().is_empty());
        drop(review);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        assert!(Review::stage(&root, b"PK\x03\x04bad", "current.zip").is_err());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    }
}
