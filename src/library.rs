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
mod scripture;
use scripture::bible;
impl Desk {
    pub fn open(&mut self, kind: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: kind != "Folder",
            directories: kind == "Folder",
            multiple: !matches!(kind, "Project" | "Scripture"),
            prompt: Some(format!("Import {kind}").into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            let _ = this.update_in(cx, |this, w, cx| match result {
                Ok(Ok(Some(files))) => this.import(files, kind, w, cx),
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
        self.status = "Importing…".into();
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { load_files(paths, kind) });
        cx.spawn_in(w, async move |this, cx| {
            let files = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if let Err(e) = this.accept(files, w, cx) {
                    this.status = e.to_string();
                }
                this.sync(cx);
            });
        })
        .detach();
    }
    fn accept(
        &mut self,
        files: Vec<Result<Loaded>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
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
                    self.status = card.notice();
                    self.drawer = "Overlays";
                    self.overlay_page = crate::overlays::page_for(p.overlays.len());
                    p.overlays.push(card);
                }
                Ok(Loaded::Image(path)) => p.media.push(path),
                Ok(Loaded::Audio(path)) => p.audio.push(path),
                Ok(Loaded::Bible(verses)) => {
                    self.install_scripture(verses, w, cx);
                    continue;
                }
                Ok(Loaded::Project(project)) => {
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
                cue: 0,
                project: p,
            };
            self.changed(w, cx);
        }
        if !themes.is_empty() {
            self.import_themes(themes, w, cx)?;
        }
        if !errors.is_empty() {
            self.status = format!("{} skipped • {}", errors.len(), errors[0]);
        }
        Ok(())
    }
    pub fn archive_session(&self) -> Result<()> {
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
    let mut files = vec![];
    let mut results = vec![];
    for path in paths {
        if path.is_dir() {
            match std::fs::read_dir(&path) {
                Ok(dir) => {
                    let mut shows = dir
                        .flatten()
                        .map(|entry| entry.path())
                        .filter(|p| ext(p) == "show")
                        .collect::<Vec<_>>();
                    shows.sort();
                    if shows.is_empty() {
                        results.push(Err(anyhow::anyhow!("No .show files in this folder")));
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
            if kind == "Project" || (only && matches!(suffix.as_str(), "project" | "fsproject")) {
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
