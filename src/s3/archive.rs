use super::client::LIMIT;
use anyhow::{Context as _, Result, ensure};

// Reject an oversized or ZIP64 directory before the ZIP parser allocates a
// table based on the declared number of files. Only regular single-disk
// archives are needed for these small FreeShow snapshots.
fn directory_count(data: &[u8]) -> Result<usize> {
    ensure!(data.len() >= 22, "Truncated archive");
    let start = data.len().saturating_sub(22 + u16::MAX as usize);
    let at = start
        + data[start..data.len() - 18]
            .windows(4)
            .rposition(|b| b == b"PK\x05\x06")
            .context("Missing ZIP directory")?;
    let end = &data[at..];
    let read = |i: usize| u16::from_le_bytes([end[i], end[i + 1]]) as usize;
    let count = read(10);
    ensure!(
        end.len() == 22 + read(20)
            && read(4) == 0
            && read(6) == 0
            && read(8) == count
            && (1..=20000).contains(&count),
        "Invalid, split or oversized ZIP directory"
    );
    ensure!(
        at < 20 || &data[at - 20..at - 16] != b"PK\x06\x07",
        "Choose a standard ZIP archive without ZIP64 extensions"
    );
    Ok(count)
}

pub(super) fn check_zip(data: &[u8], upload: bool) -> Result<usize> {
    use async_zip::base::read::seek::ZipFileReader;
    use futures::io::{BufReader, Cursor};
    ensure!(
        (4..=LIMIT).contains(&(data.len() as u64)) && data.starts_with(b"PK\x03\x04"),
        "Select a FreeShow backup ZIP up to 64 MiB"
    );
    let expected = directory_count(data)?;
    let zip = futures::executor::block_on(ZipFileReader::new(BufReader::new(Cursor::new(data))))
        .map_err(|_| anyhow::anyhow!("Invalid ZIP directory"))?;
    let members = zip.file().entries();
    ensure!(
        members.len() == expected,
        "Backup has too many documents or is empty"
    );
    let mut total = 0u64;
    for item in members {
        total = total.saturating_add(item.uncompressed_size());
        ensure!(total <= 512 * 1024 * 1024, "Backup expands beyond 512 MiB");
        if upload {
            let name = item
                .filename()
                .as_str()
                .map_err(|_| anyhow::anyhow!("Invalid member name"))?
                .replace('\\', "/")
                .to_ascii_lowercase();
            let store = name.strip_prefix("config/").unwrap_or(&name);
            ensure!(
                name == "shows/"
                    || name == "config/"
                    || (name.starts_with("shows/") && name.ends_with(".show"))
                    || matches!(
                        store,
                        "shows_content.json"
                            | "settings.json"
                            | "settings_synced.json"
                            | "synced_settings.json"
                            | "themes.json"
                            | "projects.json"
                            | "events.json"
                            | "stage.json"
                            | "overlays.json"
                            | "templates.json"
                    ),
                "Choose a local FreeShow backup containing only shows and portable library documents. Other files and credential archives are not accepted."
            );
        }
    }
    Ok(members.len())
}

#[cfg(test)]
mod tests {
    use super::check_zip;
    use async_zip::{Compression, ZipEntryBuilder, base::write::ZipFileWriter};
    fn zip(member: &str, wide: bool) -> Vec<u8> {
        futures::executor::block_on(async {
            let mut archive = ZipFileWriter::new(Vec::new());
            if wide {
                archive = archive.force_zip64();
            }
            archive
                .write_entry_whole(
                    ZipEntryBuilder::new(member.to_owned().into(), Compression::Deflate),
                    b"example",
                )
                .await
                .unwrap();
            archive.close().await.unwrap()
        })
    }
    #[test]
    fn manual_upload_rejects_credential_stores_and_unrelated_documents() {
        for name in [
            "ACCESS.json",
            "Config/DRIVE_API_KEY.json",
            "credentials.txt",
            "media.mov",
        ] {
            let bytes = zip(name, false);
            assert!(check_zip(&bytes, true).is_err());
        }
        for name in ["SHOWS/Intro.show", "PROJECTS.json", "Config/SETTINGS.json"] {
            let bytes = zip(name, false);
            assert_eq!(check_zip(&bytes, true).unwrap(), 1);
            assert_eq!(check_zip(&bytes, false).unwrap(), 1);
        }
    }
    #[test]
    fn directory_is_bounded_before_parsing_archive_entries() {
        let mut data = zip("SHOWS/Welcome.show", false);
        for n in 0..data.len() {
            assert!(check_zip(&data[..n], false).is_err());
        }
        let at = data.len() - 22;
        data[at + 8..at + 12].copy_from_slice(&[255; 4]);
        assert!(check_zip(&data, false).is_err());
        let wide = zip("SHOWS/Welcome.show", true);
        assert!(check_zip(&wide, false).is_err());
    }
}
