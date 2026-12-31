//! Read only ordinary SQLite tables in a private copy. The original file
//! never becomes the target of an SQLite connection, journal or sidecar.
use super::*;
use rusqlite::{
    Connection, OpenFlags, Row,
    config::DbConfig::*,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit::*,
    types::ValueRef,
};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Write},
};

const TABLES: [&str; 5] = ["song", "word", "songs", "authors", "authors_songs"];
const MAX_RECORD: usize = 2 * 1024 * 1024;
struct Db {
    db: Connection,
    tables: HashSet<String>,
}
fn authorize(ctx: AuthContext<'_>) -> Authorization {
    let ok = match ctx.action {
        AuthAction::Select => true,
        AuthAction::Read { table_name, .. } => {
            ctx.database_name == Some("main")
                && TABLES
                    .iter()
                    .chain(["sqlite_master", "sqlite_schema"].iter())
                    .any(|t| table_name.eq_ignore_ascii_case(t))
        }
        _ => false,
    };
    if ok && ctx.accessor.is_none() {
        Authorization::Allow
    } else {
        Authorization::Deny
    }
}
fn inactive(path: &Path) -> Result<()> {
    for suffix in ["-wal", "-journal"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        match fs::symlink_metadata(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Ok(m) if m.is_file() && m.len() == 0 => (),
            _ => anyhow::bail!(
                "Close the original app and select a checkpointed copy without a WAL or journal"
            ),
        }
    }
    Ok(())
}
impl Db {
    fn open(path: &Path, copy: &Path, deadline: Instant) -> Result<Self> {
        inactive(path)?;
        let meta = store::regular(path)?;
        ensure!(
            (100..=MAX_BYTES).contains(&meta.len()),
            "Invalid database size"
        );
        let mut file = File::open(path)?;
        let mut header = [0u8; 100];
        file.read_exact(&mut header)?;
        ensure!(
            header.starts_with(b"SQLite format 3\0"),
            "Expected an SQLite 3 song database"
        );
        {
            let mut out = File::create_new(copy)?;
            out.write_all(&header)?;
            let n = std::io::copy(&mut file.take(meta.len() - 100 + 1), &mut out)?;
            let current = store::regular(path)?;
            ensure!(
                n + 100 == meta.len()
                    && current.len() == meta.len()
                    && current.modified().ok() == meta.modified().ok(),
                "Database changed while copying"
            );
        }
        inactive(path)?;
        let db = Connection::open_with_flags(
            copy,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        db.busy_timeout(Duration::ZERO)?;
        for (setting, value) in [
            (SQLITE_DBCONFIG_DEFENSIVE, true),
            (SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
            (SQLITE_DBCONFIG_ENABLE_VIEW, false),
            (SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
            (SQLITE_DBCONFIG_DQS_DML, false),
        ] {
            db.set_db_config(setting, value)?;
        }
        for (limit, n) in [
            (SQLITE_LIMIT_ATTACHED, 0),
            (SQLITE_LIMIT_LENGTH, MAX_RECORD as i32),
            (SQLITE_LIMIT_COLUMN, 256),
            (SQLITE_LIMIT_SQL_LENGTH, 65536),
            (SQLITE_LIMIT_EXPR_DEPTH, 32),
            (SQLITE_LIMIT_COMPOUND_SELECT, 4),
            (SQLITE_LIMIT_VDBE_OP, 20000),
        ] {
            db.set_limit(limit, n)?;
        }
        let mut ticks = 0;
        db.progress_handler(
            1000,
            Some(move || {
                ticks += 1;
                ticks > 100_000 || Instant::now() >= deadline
            }),
        );
        db.execute_batch("PRAGMA query_only=ON; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-4096; PRAGMA mmap_size=0;")?;
        db.authorizer(Some(authorize));
        let mut tables = HashSet::new();
        {
            let mut stmt =
                db.prepare("SELECT name, sql FROM sqlite_master WHERE type='table' LIMIT 513")?;
            let mut rows = stmt.query([])?;
            let mut n = 0;
            while let Some(row) = rows.next()? {
                n += 1;
                ensure!(n <= 512, "Too many database tables");
                let name = row.get_ref(0)?.as_str()?.to_ascii_lowercase();
                if TABLES.contains(&name.as_str()) {
                    let ddl = row.get_ref(1)?.as_str()?;
                    ensure!(
                        ddl.get(..13)
                            .is_some_and(|s| s.eq_ignore_ascii_case("CREATE TABLE ")),
                        "Expected ordinary song tables"
                    );
                    tables.insert(name);
                }
            }
        }
        ensure!(
            tables
                .iter()
                .any(|s| matches!(s.as_str(), "song" | "word" | "songs")),
            "Not a supported song database"
        );
        Ok(Self { db, tables })
    }
    // All table and column strings below come from fixed Rust call sites.
    // Values and identifiers from SQLite are never interpolated into SQL.
    fn columns(&self, table: &str) -> Result<HashSet<String>> {
        ensure!(
            TABLES.contains(&table) && self.tables.contains(table),
            "Missing database table {table}"
        );
        let stmt = self
            .db
            .prepare(&format!("SELECT * FROM \"{table}\" LIMIT 0"))?;
        Ok(stmt
            .column_names()
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect())
    }
    fn rows(
        &self,
        table: &str,
        columns: &[&str],
        mut visit: impl FnMut(&Row) -> Result<()>,
    ) -> Result<()> {
        let names = self.columns(table)?;
        let projection = columns
            .iter()
            .map(|&key| {
                if key == "rowid" || names.contains(key) {
                    format!("\"{key}\"")
                } else {
                    "NULL".to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        let mut stmt = self.db.prepare(&format!(
            "SELECT {projection} FROM \"{table}\" NOT INDEXED LIMIT 120001"
        ))?;
        let mut rows = stmt.query([])?;
        let mut count = 0;
        while let Some(row) = rows.next()? {
            count += 1;
            ensure!(count <= 120000, "Too many database records");
            visit(row)?;
        }
        Ok(())
    }
}
fn text(row: &Row, i: usize) -> Result<String> {
    Ok(match row.get_ref(i)? {
        ValueRef::Text(b) | ValueRef::Blob(b) => {
            ensure!(b.len() <= 16384, "Metadata field exceeds 16 KiB");
            std::str::from_utf8(b)?.to_string()
        }
        ValueRef::Integer(n) => n.to_string(),
        ValueRef::Real(n) => n.to_string(),
        ValueRef::Null => String::new(),
    })
}
fn body<'a>(row: &'a Row, i: usize) -> Result<&'a [u8]> {
    match row.get_ref(i)? {
        ValueRef::Text(b) | ValueRef::Blob(b) if !b.is_empty() && b.len() <= MAX_RECORD => Ok(b),
        _ => anyhow::bail!("Empty or invalid lyrics"),
    }
}
#[derive(Default)]
struct Meta {
    title: String,
    info: V,
    notes: String,
    uid: String,
}
fn easy(out: &mut Sink, words: &Db, songs: Option<&Db>) -> Result<()> {
    let mut metadata = HashMap::new();
    let mut budget = 48usize * 1024 * 1024;
    if let Some(db) = songs {
        db.rows("song",&["rowid","title","author","copyright","reference_number","description","song_uid","administrator","tags"],|row|{
            let id=row.get::<_,i64>(0)?;
            let fields=(1..9).map(|i|text(row,i)).collect::<Result<Vec<_>>>()?;
            for f in &fields{budget=budget.checked_sub(f.len()).context("Too much song metadata")?;}
            ensure!(metadata.len()<MAX_SONGS*2,"Too many EasyWorship titles");
            let info=json!({"author":fields[1],"copyright":fields[2],"CCLI":fields[3],"publisher":fields[6],"keywords":fields[7]});
            let m=Meta{title:fields[0].clone(),info,notes:fields[4].clone(),uid:fields[5].clone()};
            ensure!(metadata.insert(id,m).is_none(),"Duplicate EasyWorship song ID");
            Ok(())
        })?;
    }
    let cols = words.columns("word")?;
    ensure!(
        cols.contains("song_id") && cols.contains("words"),
        "Missing EasyWorship words"
    );
    let mut missing = 0;
    words.rows("word", &["song_id", "words"], |row| {
        let song = (|| {
            let key = row.get::<_, i64>(0)?;
            let raw = body(row, 1)?;
            let content = crate::formats::song_rtf(raw)?;
            let mut m = metadata.remove(&key).unwrap_or_else(|| {
                missing += 1;
                Meta::default()
            });
            if m.info.is_null() {
                m.info = json!({});
            }
            let mut show = labelled(&content, &m.title, "easyworship", m.info, &m.notes)?;
            show.data["gpuiSongId"] = json!(m.uid);
            Ok(show)
        })();
        out.push("EasyWorship", song)
    })?;
    if missing > 0 {
        out.book.warnings.push(format!("{missing} EasyWorship records without titles • Select matching Songs.db with the words file for metadata."));
    }
    Ok(())
}
fn authors(db: &Db) -> Result<HashMap<i64, [String; 2]>> {
    let mut map = HashMap::<i64, [String; 2]>::new();
    if !db.tables.contains("authors") || !db.tables.contains("authors_songs") {
        return Ok(map);
    }
    let mut names = HashMap::new();
    let mut budget = 16usize * 1024 * 1024;
    db.rows("authors", &["id", "display_name"], |r| {
        let name = text(r, 1)?;
        budget = budget.checked_sub(name.len()).context("Too many authors")?;
        names.insert(r.get::<_, i64>(0)?, name);
        Ok(())
    })?;
    db.rows(
        "authors_songs",
        &["song_id", "author_id", "author_type"],
        |r| {
            if let Some(name) = names.get(&r.get::<_, i64>(1)?) {
                let target = &mut map.entry(r.get::<_, i64>(0)?).or_default()
                    [usize::from(text(r, 2)? == "music")];
                budget = budget
                    .checked_sub(name.len() + 2)
                    .context("Too many song credits")?;
                ensure!(
                    target.len() + name.len() <= 16384,
                    "Too many credits per song"
                );
                if !target.is_empty() {
                    target.push_str(", ");
                }
                target.push_str(name);
            }
            Ok(())
        },
    )?;
    Ok(map)
}
fn songs(out: &mut Sink, db: &Db) -> Result<()> {
    let columns = db.columns("songs")?;
    if columns.contains("lyrics") {
        let authors = authors(db)?;
        db.rows("songs",&["id","title","lyrics","verse_order","copyright","ccli_number","comments","alternate_title"],|r|{
            let song=(||{
                let [author,artist]=authors.get(&r.get::<_,i64>(0)?).cloned().unwrap_or_default();
                let meta=json!({"copyright":text(r,4)?,"CCLI":text(r,5)?,"author":author,"artist":artist,"alternateTitle":text(r,7)?});
                openlp(std::str::from_utf8(body(r,2)?)?,&text(r,3)?,&text(r,1)?,meta,&text(r,6)?)
            })();
            out.push("OpenLP",song)
        })
    } else {
        ensure!(
            columns.contains("song_text"),
            "Expected OpenLP or SoftProjector songs"
        );
        db.rows("songs",&["title","song_text","number","words","music","notes","tune"],|r|{
            let song=(||{
                let meta=json!({"number":text(r,2)?,"author":text(r,3)?,"composer":text(r,4)?,"key":text(r,6)?});
                labelled(std::str::from_utf8(body(r,1)?)?,&text(r,0)?,"softprojector",meta,&text(r,5)?)
            })();
            out.push("SoftProjector",song)
        })
    }
}
pub(super) fn import(out: &mut Sink, files: &[&Path], stage: &Path) -> Result<()> {
    ensure!(files.len() <= 16, "Choose up to 16 database files");
    // Remove scratch copies (including any unrelated tables) before review.
    let scratch = tempfile::tempdir_in(stage)?;
    let mut dbs = vec![];
    for (i, path) in files.iter().enumerate() {
        dbs.push(Db::open(
            path,
            &scratch.path().join(format!("copy-{i}.sqlite")),
            out.deadline,
        )?);
    }
    for (i, db) in dbs.iter().enumerate() {
        if db.tables.contains("songs") {
            songs(out, db)?;
        }
        if db.tables.contains("word") {
            let mut matching = dbs.iter().enumerate().filter(|(j, other)| {
                files[*j].parent() == files[i].parent() && other.tables.contains("song")
            });
            let metadata = matching.next().map(|(_, s)| s);
            ensure!(
                matching.next().is_none(),
                "Choose one matching Songs.db per folder"
            );
            easy(out, db, metadata)?;
        }
        if db.tables.contains("song") {
            ensure!(
                dbs.iter()
                    .enumerate()
                    .any(|(j, other)| files[j].parent() == files[i].parent()
                        && other.tables.contains("word")),
                "Select SongWords.db or SongsWords.db along with Songs.db"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricted_reader_cannot_write_attach_read_unrelated_data_or_invoke_functions() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("songs.db");
        Connection::open(&source).unwrap().execute_batch("CREATE TABLE song(title TEXT); INSERT INTO song VALUES ('Training'); CREATE TABLE account(email TEXT);").unwrap();
        let db = Db::open(
            &source,
            &dir.path().join("copy.db"),
            Instant::now() + Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(
            db.db
                .query_row("SELECT title FROM song", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "Training"
        );
        for sql in [
            "DELETE FROM song",
            "ATTACH ':memory:' AS extra",
            "SELECT email FROM account",
            "SELECT upper(title) FROM song",
            "PRAGMA writable_schema=ON",
        ] {
            assert!(db.db.prepare(sql).is_err(), "{sql}");
        }
    }
}
