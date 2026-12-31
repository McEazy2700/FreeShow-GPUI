use super::*;
use async_zip::{Compression, ZipEntryBuilder, base::write::ZipFileWriter};
use rusqlite::Connection;

fn easy(dir: &Path) -> Vec<PathBuf> {
    let titles = dir.join("Songs.db");
    let words = dir.join("SongWords.db");
    let db = Connection::open(&titles).unwrap();
    db.execute_batch("CREATE TABLE song(title TEXT,author TEXT,reference_number TEXT,song_uid TEXT,description TEXT); INSERT INTO song(rowid,title,author,reference_number,song_uid,description) VALUES(42,'Room assignment','Example','721','unique-id','Operator only'); CREATE TABLE private(token TEXT); INSERT INTO private VALUES ('not-for-library')").unwrap();
    let db = Connection::open(&words).unwrap();
    db.execute_batch("CREATE TABLE word(song_id INTEGER,words BLOB)")
        .unwrap();
    let rtf=br"{\rtf1\ansi\ansicpg1252{\fonttbl{\f0 Arial;}}{\pard Verse 1\par}{\pard Meeting in Caf\'e9\par}{\pard{\*\sdslidemarker 1}Private\par}{\pard Level \u51?\par}{\pard Chorus\par}{\pard Reception\par}}";
    db.execute(
        "INSERT INTO word(song_id,words) VALUES (42,?)",
        [rtf.as_slice()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO word(song_id,words) VALUES (44,?)",
        ["{\\rtf1 invalid"],
    )
    .unwrap();
    vec![words, titles]
}
fn archive(path: &Path, files: Vec<(&str, Vec<u8>)>) {
    futures::executor::block_on(async {
        let mut z = ZipFileWriter::new(Vec::new());
        for (key, data) in files {
            z.write_entry_whole(
                ZipEntryBuilder::new(key.to_owned().into(), Compression::Deflate),
                &data,
            )
            .await
            .unwrap();
        }
        fs::write(path, z.close().await.unwrap()).unwrap();
    });
}
#[test]
fn paired_easyworship_files_use_song_id_and_ignore_unrelated_tables() {
    let d = tempfile::tempdir().unwrap();
    let paths = easy(d.path());
    let initial = fs::read(&paths[0]).unwrap();
    let root = d.path().join("library");
    let copy = stage(&root, &paths).unwrap();
    assert_eq!(copy.book.entries.len(), 1);
    assert_eq!(copy.book.skipped, 1);
    let show = copy.book.load(0).unwrap();
    assert_eq!(show.name(), "Room assignment");
    assert_eq!(show.data["meta"]["CCLI"], "721");
    assert_eq!(
        show.data["layouts"][show.layout()]["notes"],
        "Operator only"
    );
    assert_eq!(
        show.cues
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>(),
        ["Meeting in Café", "Level 3", "Reception"]
    );
    assert_eq!(show.cues[0].group, "Verse 1");
    assert!(!show.data.to_string().contains("not-for-library"));
    drop(copy);
    assert!(Book::list(&root).unwrap().is_empty());
    assert_eq!(initial, fs::read(&paths[0]).unwrap());
    let copy = stage(&root, &paths[..1]).unwrap();
    assert_eq!(copy.book.load(0).unwrap().name(), "Meeting in Café");
    assert!(stage(&root, &paths[1..]).is_err());
}
#[test]
fn openlp_sqlite_import_preserves_credit_roles_order_children_and_chords() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("songs.sqlite");
    Connection::open(&p).unwrap().execute_batch(r#"
        CREATE TABLE songs(id INTEGER,title TEXT,lyrics TEXT,verse_order TEXT,ccli_number TEXT);
        CREATE TABLE authors(id INTEGER, display_name TEXT);
        CREATE TABLE authors_songs(song_id INTEGER,author_id INTEGER,author_type TEXT);
        INSERT INTO songs VALUES(5,'Training','<song><lyrics><verse type="v" label="1"><![CDATA[{b}First{/b}
[---]
Second]]></verse><verse type="c" label="1"><![CDATA[[C]Entrance]]></verse></lyrics></song>','C1 V1 C1','981');
        INSERT INTO authors VALUES(17,'Alex'),(19,'Jo');
        INSERT INTO authors_songs VALUES(5,19,'music'),(5,17,'words');
    "#).unwrap();
    let review = stage(&d.path().join("library"), &[p]).unwrap();
    let s = review.book.load(0).unwrap();
    assert_eq!(s.data["meta"]["author"], "Alex");
    assert_eq!(s.data["meta"]["artist"], "Jo");
    assert_eq!(s.cues[0].text, "Entrance");
    assert_eq!(s.cues[0].id, s.cues[3].id);
    assert!(s.cues[2].child);
    assert_eq!(s.cues[1].text, "First");
    assert!(s.cues[0].layers[0].chords.is_some());
    let exported = songbeamer::write(&s).unwrap();
    let path = d.path().join("training.sng");
    fs::write(&path, exported).unwrap();
    let again = crate::text::load(&path).unwrap();
    assert_eq!(again.cues.len(), 4);
    assert_eq!(again.cues[0].id, again.cues[3].id);
    assert!(again.cues[0].layers[0].chords.is_some());
}
#[test]
fn journal_views_invalid_and_mixed_archives_cannot_publish() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("songs.sqlite");
    let root = d.path().join("library");
    let fail = || assert!(stage(&root, std::slice::from_ref(&p)).is_err());
    fs::write(&p, b"not sqlite").unwrap();
    fail();
    fs::write(&p, b"").unwrap();
    Connection::open(&p)
        .unwrap()
        .execute_batch("CREATE VIEW songs AS SELECT 1 AS id, 'test' AS title, 'text' AS lyrics;")
        .unwrap();
    fail();
    let paths = easy(d.path());
    let zip = d.path().join("backup.zip");
    archive(
        &zip,
        vec![("../SongWords.db", fs::read(&paths[0]).unwrap())],
    );
    assert!(stage(&root, std::slice::from_ref(&zip)).is_err());
    archive(
        &zip,
        vec![
            ("Data/SongWords.db", fs::read(&paths[0]).unwrap()),
            ("Data/Songs.db", fs::read(&paths[1]).unwrap()),
        ],
    );
    assert_eq!(stage(&root, &[zip]).unwrap().book.entries.len(), 1);
    fs::write(d.path().join("SongWords.db-wal"), b"uncommitted").unwrap();
    assert!(stage(&root, &paths).is_err());
    assert!(Book::list(&root).unwrap().is_empty());
}
#[test]
fn videopsalm_zip_handles_bare_keys_and_literal_line_breaks() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("agenda.vpc");
    archive(&p,vec![("book.json",b"{Text:\"Training\",Songs:[{Text:\"Day one\",ID:2,Author:\"Pat\",Sequence:\"V1 C1 V1\",Verses:[{Text:\"Location: East\nLevel 2\"},{Text:\"Reception\"}]}]}".to_vec())]);
    let review = stage(&d.path().join("collection"), &[p]).unwrap();
    let show = review.book.load(0).unwrap();
    assert_eq!(show.cues[0].text, "Location: East\nLevel 2");
    assert_eq!(show.cues[0].id, show.cues[2].id);
    assert_eq!(show.data["meta"]["author"], "Pat");
}
#[test]
fn softprojector_and_heading_text_share_a_reviewable_collection() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("meeting.sps");
    Connection::open(&p).unwrap().execute_batch("CREATE TABLE Songs(title TEXT,number INTEGER,words TEXT,song_text TEXT); INSERT INTO Songs VALUES ('Map',42,'Organizer','Section A\nEntrance\n\nSection B\nExit');").unwrap();
    let t = d.path().join("Labeled.txt");
    fs::write(
        &t,
        "[Verse 1]\r\nFirst room\r\n--\r\nSecond room\r\nChorus\r\nAtrium",
    )
    .unwrap();
    let copy = stage(&d.path().join("root"), &[p, t]).unwrap();
    assert_eq!(copy.book.entries.len(), 2);
    let s = copy.book.load(0).unwrap();
    assert_eq!(s.cues.len(), 3);
    assert_eq!(s.cues[2].group, "Chorus");
    assert_eq!(copy.book.load(1).unwrap().data["meta"]["number"], "42");
}
impl Desk {
    pub(crate) fn exercise_songbooks(&mut self, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        use super::super::Action as A;
        use crate::Cmd::{Catalog, Page};
        assert!(crate::operator::DATA.get().is_some());
        match n {
            0 => self.import(easy(&crate::home()), "Shows", w, cx),
            1 => {
                assert!(self.catalog.migration.pending.is_some(), "{}", self.status);
                self.handle(Catalog(A::Migration(migration::Action::Confirm)), w, cx);
            }
            2 => {
                assert_eq!(
                    self.catalog.book.as_ref().unwrap().entries.len(),
                    1,
                    "{}",
                    self.status
                );
                self.handle(Catalog(A::Migration(migration::Action::Library)), w, cx);
                self.handle(Catalog(A::Preview(0)), w, cx);
            }
            3 => {
                assert_eq!(
                    self.catalog.preview.as_ref().unwrap().1.show().name(),
                    "Room assignment"
                );
                self.handle(Catalog(A::Add(false)), w, cx);
            }
            4 => {
                assert_eq!(self.show().name(), "Room assignment", "{}", self.status);
                self.handle(Page("Show"), w, cx);
            }
            _ => unreachable!(),
        }
    }
}
