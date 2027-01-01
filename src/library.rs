use super::*;
use std::path::Path;

#[derive(Default)]
pub struct Player(
    pub Option<freeshow_media::Player>,
    pub(crate) crate::audio::Mixer,
    pub(crate) Option<PathBuf>,
);
impl Player {
    pub fn stop(&mut self) {
        self.0 = None;
        self.1.stop_all();
        self.2 = None;
    }
    pub fn play(&mut self, p: &Path, output: Option<freeshow_media::Endpoint>) -> Result<()> {
        ensure!(
            local_file(p)
                && matches!(
                    ext(p).as_str(),
                    "mp3" | "wav" | "wma" | "m4a" | "aac" | "flac" | "ogg"
                ),
            "Select a supported audio file"
        );
        self.0 = Some(freeshow_media::Player::open_on(p, false, output)?);
        self.2 = Some(p.to_owned());
        Ok(())
    }
}
// A project name, path or slide key cannot identify the active session:
// another copy can be opened, or Undo can bring the old one back. Keep
// this ticket on the operator, outside project snapshots and undo history.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ImportTarget(u64);

impl ImportTarget {
    pub(crate) fn invalidate(&mut self) {
        self.0 = self.0.wrapping_add(1);
    }

    fn begin(&mut self, paths: &[PathBuf], kind: &str) -> Self {
        // The last open request wins even when the earlier read finishes first.
        // Ordinary concurrent appends to this project may complete in any order.
        if kind == "Project" || matches!(paths, [p] if project_file(p)) {
            self.invalidate();
        }
        *self
    }

    fn check(self, expected: Self) -> Result<()> {
        ensure!(
            self == expected,
            "Import cancelled • the active project changed or another project was opened"
        );
        Ok(())
    }
}

fn project_file(path: &Path) -> bool {
    matches!(ext(path).as_str(), "project" | "fsproject")
}

mod scripture;
pub(crate) use scripture::BOOKS as BIBLE_BOOKS;
use scripture::bible;
impl Desk {
    pub fn open(&mut self, kind: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        let folder = matches!(kind, "Folder" | "Audio folder" | "Media folder");
        let expected = self.import_target;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: !matches!(kind, "Project" | "Scripture"),
            prompt: Some(format!("Import {kind}").into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            let _ = this.update_in(cx, |this, w, cx| match result {
                Ok(Ok(Some(files))) => {
                    if let Err(e) = this.import_target.check(expected) {
                        this.status = e.to_string();
                        cx.notify();
                        return;
                    }
                    this.import(files, kind, w, cx);
                }
                Ok(Err(e)) => {
                    this.status = e.to_string();
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }
    pub fn import(
        &mut self,
        paths: Vec<PathBuf>,
        kind: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kind == "Songbooks"
            || (kind == "Shows"
                && paths.iter().any(|p| {
                    matches!(ext(p).as_str(), "db" | "sqlite" | "sqlite3" | "sps" | "vpc")
                }))
        {
            self.import_songbooks(paths, w, cx);
            return;
        }
        let expected = self.import_target.begin(&paths, kind);
        self.status = "Importing…".into();
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { load_files(paths, kind) });
        cx.spawn_in(w, async move |this, cx| {
            let files = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if let Err(e) = this.accept(expected, files, w, cx) {
                    this.status = e.to_string();
                }
                this.sync(cx);
            });
        })
        .detach();
    }
    fn accept(
        &mut self,
        expected: ImportTarget,
        files: Vec<Result<Loaded>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        // Check before committing the editor, archiving or touching history.
        self.import_target.check(expected)?;
        self.status.clear();
        if self.page == "Edit" && self.editor.changed(self.show(), cx) {
            self.execute(Apply, w, cx)?;
        }
        let mut p = self.project().clone();
        let mut keys = p
            .shows
            .iter()
            .map(|s| s.key.clone())
            .collect::<std::collections::HashSet<_>>();
        let mut media: std::collections::HashSet<_> = p.media.iter().cloned().collect();
        let mut audio: std::collections::HashSet<_> = p.audio.iter().cloned().collect();
        let mut skipped = 0;
        let mut other = false;
        let mut themes = vec![];
        let mut changed = false;
        let mut select = self.selection.show;
        let mut errors = vec![];
        for item in files {
            match item {
                Ok(Loaded::Themes(group)) => {
                    themes.extend(group);
                    continue;
                }
                Ok(Loaded::Overlay(card)) => {
                    other = true;
                    self.status = card.notice();
                    self.drawer = "Overlays";
                    self.overlay_page = crate::overlays::page_for(p.overlays.len());
                    p.overlays.push(card);
                }
                Ok(Loaded::Image(path)) => {
                    if media.insert(path.clone()) {
                        p.media.push(path)
                    } else {
                        skipped += 1;
                        continue;
                    }
                }
                Ok(Loaded::Audio(path)) => {
                    if audio.insert(path.clone()) {
                        p.audio.push(path)
                    } else {
                        skipped += 1;
                        continue;
                    }
                }
                Ok(Loaded::Bible(verses)) => {
                    self.install_scripture(verses, w, cx);
                    continue;
                }
                Ok(Loaded::Project(project)) => {
                    other = true;
                    self.archive_session()?;
                    p = project;
                    let hidden = p.hidden_project_entries();
                    if hidden > 0 {
                        self.status = format!("{hidden} unsupported items retained for export");
                    }
                    select = 0;
                    self.page = "Show";
                }
                Ok(Loaded::Show(mut s)) => {
                    other = true;
                    if s.data["origin"] == "propresenter" {
                        let issues = s.data["gpuiProPresenter"]["review"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(V::as_str)
                            .collect::<Vec<_>>();
                        self.status = if issues.is_empty() {
                            format!("Imported {} static ProPresenter slides", s.cues.len())
                        } else {
                            format!("ProPresenter • review {}", issues.join(", "))
                        };
                    }
                    if s.data["origin"] == "powerpoint" {
                        let issues = s.data["gpuiPptx"]["unsupported"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(V::as_str)
                            .collect::<Vec<_>>();
                        self.status = if issues.is_empty() {
                            format!("Imported {} static PowerPoint slides", s.cues.len())
                        } else {
                            format!("PowerPoint • review unsupported {}", issues.join(", "))
                        };
                    }
                    while !keys.insert(s.key.clone()) {
                        s.key = id();
                    }
                    select = p.shows.len();
                    p.shows.push(Arc::new(s));
                    self.page = "Show";
                }
                Err(e) => {
                    errors.push(e.to_string());
                    continue;
                }
            }
            changed = true;
        }
        if changed {
            self.checkpoint();
            self.selection = Selection {
                show: select,
                cue: if other { 0 } else { self.selection.cue },
                project: p,
            };
            self.changed(w, cx);
        }
        if !themes.is_empty() {
            self.import_themes(themes, w, cx)?;
        }
        if skipped > 0 && !other {
            self.status = format!("Skipped {skipped} files already in the project");
        }
        if !errors.is_empty() {
            self.status = format!("{} skipped • {}", errors.len(), errors[0]);
        }
        Ok(())
    }
    pub fn archive_session(&mut self) -> Result<()> {
        self.writer.flush()?;
        let current = self.writer.path();
        if current.is_file() {
            let folder = home().join("projects");
            std::fs::create_dir_all(&folder)?;
            let dest = folder.join(format!(
                "{}-{}.fsproject",
                chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"),
                &id()[..6]
            ));
            // The writer replaces its file atomically, so an existing snapshot is immutable.
            if std::fs::hard_link(current, &dest).is_err() {
                std::fs::copy(current, dest)?;
            }
        }
        self.leave_project_home();
        // Every successful New/Open, including a project opened from the
        // catalog or organizer, passes this boundary just before replacement.
        self.import_target.invalidate();
        Ok(())
    }
    pub fn export(&self, project: bool, upstream: bool, cx: &mut Context<Self>) -> Result<()> {
        let document = if upstream {
            Export::Exchange(self.project().clone())
        } else if project {
            Export::Native(self.project().clone())
        } else {
            Export::Show(self.project().shows[self.selection.show].clone())
        };
        self.save_as(document, cx)
    }
    pub fn export_songbeamer(&self, cx: &mut Context<Self>) -> Result<()> {
        self.save_as(
            Export::SongBeamer(self.project().shows[self.selection.show].clone()),
            cx,
        )
    }
    pub fn export_powerpoint(&self, cx: &mut Context<Self>) -> Result<()> {
        self.save_as(
            Export::PowerPoint(self.project().shows[self.selection.show].clone()),
            cx,
        )
    }
    pub fn export_lyrics(&self, cx: &mut Context<Self>) -> Result<()> {
        self.save_as(
            Export::Lyrics(self.project().shows[self.selection.show].clone()),
            cx,
        )
    }
    pub fn export_handout(&self, all: bool, cx: &mut Context<Self>) -> Result<()> {
        let p = self.project();
        let (name, shows) = if all {
            (p.name.clone(), p.shows.clone())
        } else {
            let s = &p.shows[self.selection.show];
            (s.name().to_string(), vec![s.clone()])
        };
        self.save_as(Export::Handout(name, shows), cx)
    }
    pub fn export_packed(&self, cx: &mut Context<Self>) -> Result<()> {
        self.save_as(Export::Packed(self.project().clone()), cx)
    }
    fn save_as(&self, document: Export, cx: &mut Context<Self>) -> Result<()> {
        let (name, ext) = document.name();
        let safe = name.replace(['/', '\\', ':', '?', '<', '>', '|', '*', '"'], "_");
        let dir = dirs::document_dir().unwrap_or_else(home);
        let rx = cx.prompt_for_new_path(&dir, Some(&format!("{safe}.{ext}")));
        // Snapshot the exact project the operator intended to export, even if
        // they edit it or start a new project before the dialog completes.
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let status = match rx.await {
                Ok(Ok(Some(mut path))) => {
                    if path.extension().is_none() {
                        path.set_extension(ext);
                    }
                    let _ = this.update(cx, |desk, cx| {
                        desk.status = "Exporting…".into();
                        cx.notify();
                    });
                    executor
                        .spawn(async move { document.write(&path) })
                        .await
                        .unwrap_or_else(|e| format!("Export failed • {e:#}"))
                }
                Ok(Err(e)) => e.to_string(),
                _ => String::new(),
            };
            let _ = this.update(cx, |desk, cx| {
                desk.status = status;
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}
enum Export {
    Native(Project),
    Exchange(Project),
    Packed(Project),
    Handout(String, Vec<Arc<Show>>),
    Show(Arc<Show>),
    Lyrics(Arc<Show>),
    SongBeamer(Arc<Show>),
    PowerPoint(Arc<Show>),
}
impl Export {
    fn name(&self) -> (&str, &'static str) {
        match self {
            Self::Handout(name, _) => (name, "pdf"),
            Self::Native(p) => (&p.name, "fsproject"),
            Self::Exchange(p) | Self::Packed(p) => (&p.name, "project"),
            Self::Show(s) => (s.name(), "show"),
            Self::Lyrics(s) => (s.name(), "xml"),
            Self::SongBeamer(s) => (s.name(), "sng"),
            Self::PowerPoint(s) => (s.name(), "pptx"),
        }
    }
    fn write(&self, path: &Path) -> Result<String> {
        match self {
            Self::Handout(_, shows) => {
                save(path, &crate::handout::render(shows)?)?;
                return Ok(format!("Saved text handout • {}", path.display()));
            }
            Self::Packed(p) => {
                let count = p.write_packed(path)?;
                return Ok(format!("Saved {} with {count} media files", path.display()));
            }
            Self::Exchange(p) => save(path, &p.interchange()?)?,
            Self::Native(p) => save_json(path, p)?,
            Self::Show(s) => save_json(path, &(&s.key, &s.data))?,
            Self::PowerPoint(s) => return crate::text::export_powerpoint(s, path),
            Self::SongBeamer(s) => {
                save(path, &crate::catalog::importers::songbeamer::write(s)?)?;
                return Ok(format!(
                    "Exported enabled SongBeamer lyrics and chord annotations • {}",
                    path.display()
                ));
            }
            Self::Lyrics(s) => {
                save(path, &crate::formats::openlyrics(s)?)?;
                return Ok(format!(
                    "Exported enabled lyrics and chord annotations • {}",
                    path.display()
                ));
            }
        }
        Ok(format!("Saved {}", path.display()))
    }
}

enum Loaded {
    Themes(Vec<V>),
    Overlay(crate::overlays::Card),
    Show(Show),
    Project(Project),
    Image(PathBuf),
    Audio(PathBuf),
    Bible(crate::scripture::Imported),
}
fn load_files(paths: Vec<PathBuf>, kind: &str) -> Vec<Result<Loaded>> {
    let kind = kind.strip_suffix(" folder").unwrap_or(kind);
    let mut files = vec![];
    let mut results = vec![];
    for path in paths {
        if !local_file(&path) {
            results.push(Err(anyhow::anyhow!("Use local files")));
            continue;
        }
        if path.is_dir() {
            match std::fs::read_dir(&path) {
                Ok(dir) => {
                    let mut shows = dir
                        .flatten()
                        .filter(|entry| entry.file_type().is_ok_and(|ty| ty.is_file()))
                        .map(|entry| entry.path())
                        .filter(|p| match kind {
                            "Media" => {
                                video::video(p)
                                    || matches!(
                                        ext(p).as_str(),
                                        "png" | "jpg" | "jpeg" | "webp" | "gif"
                                    )
                            }
                            "Audio" => matches!(
                                ext(p).as_str(),
                                "mp3" | "wav" | "wma" | "m4a" | "aac" | "flac" | "ogg"
                            ),
                            _ => ext(p) == "show",
                        })
                        .take(10001)
                        .collect::<Vec<_>>();
                    if shows.len() > 10000 {
                        results.push(Err(anyhow::anyhow!(
                            "Choose a folder with at most 10,000 matching files"
                        )));
                        continue;
                    }
                    shows.sort();
                    if shows.is_empty() {
                        results.push(Err(anyhow::anyhow!("No matching files in this folder")));
                    }
                    files.extend(shows);
                }
                Err(e) => results.push(Err(e.into())),
            }
        } else {
            files.push(path);
        }
    }
    let only = files.len() == 1;
    for path in files {
        let result = (|| -> Result<Loaded> {
            let suffix = ext(&path);
            if kind == "Project" || (only && project_file(&path)) {
                return Ok(Loaded::Project(if suffix == "project" {
                    Project::from_export(&path)?
                } else {
                    Project::read(&path)?
                }));
            }
            if kind == "Themes" || matches!(suffix.as_str(), "fstheme" | "theme") {
                return Ok(Loaded::Themes(crate::theme::read(&path)?));
            }
            if kind == "Overlays" || matches!(suffix.as_str(), "fsoverlay" | "fso" | "overlay") {
                return Ok(Loaded::Overlay(crate::overlays::Card::import(
                    &path,
                    &home().join("imports"),
                )?));
            }
            Ok(match kind {
                "Media" => {
                    ensure!(
                        video::video(&path)
                            || matches!(suffix.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif"),
                        "Choose a local image or video"
                    );
                    Loaded::Image(path.clone())
                }
                "Audio" => {
                    ensure!(
                        matches!(
                            suffix.as_str(),
                            "mp3" | "wav" | "wma" | "m4a" | "aac" | "flac" | "ogg"
                        ),
                        "Choose an audio file"
                    );
                    Loaded::Audio(path.clone())
                }
                "Scripture" => Loaded::Bible(crate::scripture::import(&path, bible(&path)?)?),
                _ => Loaded::Show(crate::text::load(&path)?),
            })
        })();
        results.push(result.map_err(|e| {
            anyhow::anyhow!(
                "{} • {}",
                path.file_name().unwrap_or_default().to_string_lossy(),
                e
            )
        }));
    }
    results
}

#[cfg(test)]
mod folders {
    use super::{Desk, ImportTarget, Loaded, load_files};

    #[test]
    fn latest_open_supersedes_pending_imports_but_appends_can_coexist() {
        let mut active = ImportTarget::default();
        let first = active.begin(&["step.show".into()], "Shows");
        let other = active.begin(&["verse.txt".into()], "Shows");
        assert!(active.check(first).is_ok() && active.check(other).is_ok());
        let old = active.begin(&["same.fsproject".into()], "Project");
        assert!(active.check(first).is_err() && active.check(other).is_err());
        let latest = active.begin(&["same.fsproject".into()], "Shows");
        assert!(active.check(old).is_err());
        assert!(active.check(latest).is_ok());
        let upstream = active.begin(&["event.PROJECT".into()], "Shows");
        assert!(active.check(latest).is_err());
        assert!(active.check(upstream).is_ok());
        active.invalidate();
        assert!(active.check(upstream).is_err());
    }

    impl Desk {
        pub(crate) fn exercise_stale_imports(
            &mut self,
            w: &mut gpui::Window,
            cx: &mut gpui::Context<Self>,
        ) {
            use crate::{Cmd::Undo, Project, Show};
            // Stand in for a parser finishing after the operator changed
            // project. Exercise the real commit path without a timing race.
            let opened = self.import_target;
            self.execute(Undo(false), w, cx).unwrap();
            let before = self.project().name.clone();
            let stale = self.accept(opened, vec![Ok(Loaded::Project(Project::empty()))], w, cx);
            assert!(stale.unwrap_err().to_string().contains("Import cancelled"));
            assert_eq!(self.project().name, before);
            let undone = self.import_target;
            self.execute(Undo(true), w, cx).unwrap();
            let count = self.project().shows.len();
            for target in [opened, undone] {
                let show = Show::new("Stale", &[]);
                let stale = self.accept(target, vec![Ok(Loaded::Show(show))], w, cx);
                assert!(stale.unwrap_err().to_string().contains("Import cancelled"));
            }
            assert_eq!(self.project().shows.len(), count);
        }
    }
    #[test]
    fn media_folders_are_shallow_filtered_sorted_and_do_not_parse_projects() {
        let tmp = tempfile::tempdir().unwrap();
        for name in [
            "b.mp4",
            "c.mp3",
            "a.PNG",
            "z.fsproject",
            "d.svg",
            "bad.show",
        ] {
            std::fs::write(tmp.path().join(name), b"unread").unwrap();
        }
        std::fs::create_dir(tmp.path().join("nested.jpeg")).unwrap();
        let files = |kind| load_files(vec![tmp.path().to_owned()], kind);
        let media = files("Media folder");
        assert_eq!(media.len(), 2);
        assert!(matches!(&media[0],Ok(Loaded::Image(path)) if path.ends_with("a.PNG")));
        assert!(matches!(&media[1],Ok(Loaded::Image(path)) if path.ends_with("b.mp4")));
        let audio = files("Audio folder");
        assert_eq!(audio.len(), 1);
        assert!(matches!(&audio[0],Ok(Loaded::Audio(path)) if path.ends_with("c.mp3")));
    }
}
