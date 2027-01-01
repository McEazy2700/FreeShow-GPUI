//! Scene presets are independent of project editing. Cueing and saving never
//! change an audience output. A Take installs immutable snapshots per output.
mod live;
mod model;
mod panel;
#[cfg(test)]
mod tests;

use crate::{Desk, Field, field, home, overlays::Card, show::id, styles::Style, value};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, PathPromptOptions, Window, prelude::*};
pub(crate) use live::Bus;
use model::{Book, FEED, PROGRAM, SNAPSHOT, Scene, toggle};
use serde_json::{Value as V, json};
use std::{cell::OnceCell, collections::BTreeMap, path::PathBuf};

#[derive(Debug, Clone)]
pub(crate) enum Action {
    New,
    Cue(String),
    Duplicate,
    Discard,
    Save,
    Delete(bool),
    Add(usize),
    Remove(usize),
    Layer(usize, i8),
    Media(bool),
    Program(bool),
    Style(usize),
    Bind(usize),
    All,
    Take,
    Clear(Option<usize>),
    Import,
    Export,
    Page(usize),
    Overlays(usize),
}

pub(crate) struct State {
    book: Book,
    error: Option<String>,
    draft: Option<Draft>,
    search: Field,
    page: usize,
    offset: usize,
    confirm: bool,
}
struct Draft {
    key: String,
    scene: Scene,
    name: Field,
    cards: BTreeMap<String, Card>,
    preview: OnceCell<std::result::Result<live::Take, String>>,
}
impl Draft {
    fn preview(&self, book: &Book) -> Result<&live::Take> {
        self.preview
            .get_or_init(|| self.compile(book).map_err(|e| e.to_string()))
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
    fn targets(&self, desk: &Desk) -> Result<Vec<usize>> {
        self.scene.targets(desk)
    }
}
impl Scene {
    fn targets(&self, desk: &Desk) -> Result<Vec<usize>> {
        let ids = &self.bindings;
        let mut targets = vec![];
        for (i, _, key) in desk.displays.scene_targets() {
            if ids.is_empty() || key.is_some_and(|k| ids.iter().any(|s| s == k)) {
                targets.push(i);
            }
        }
        ensure!(
            ids.is_empty() || targets.len() == ids.len(),
            "Missing output. Remap the scene bindings first"
        );
        ensure!(!targets.is_empty(), "No audience output");
        Ok(targets)
    }
}
fn watched(v: &str, hint: &'static str, w: &mut Window, cx: &mut Context<Desk>) -> Field {
    let f = field(v, hint, 1, w, cx);
    cx.subscribe(&f, |_, _, _: &gpui_component::input::InputEvent, cx| {
        cx.notify()
    })
    .detach();
    f
}
fn path() -> PathBuf {
    home().join("scenes.json")
}
impl State {
    fn select(&mut self, key: String, scene: Scene, w: &mut Window, cx: &mut Context<Desk>) {
        let cards = scene
            .content
            .overlays
            .iter()
            .filter_map(|k| self.book.overlays.get(k).map(|c| (k.clone(), c.clone())))
            .collect();
        self.draft = Some(Draft {
            key,
            name: watched(&scene.name, "Scene name", w, cx),
            scene,
            cards,
            preview: OnceCell::new(),
        });
        self.confirm = false;
        self.offset = 0;
    }
    fn dirty(&self, cx: &gpui::App) -> bool {
        self.draft.as_ref().is_some_and(|d| {
            self.book.scenes.get(&d.key) != Some(&d.scene) || value(&d.name, cx) != d.scene.name
        })
    }
    fn commit(&mut self, mut book: Book) -> Result<()> {
        ensure!(
            self.error.is_none(),
            "Fix the unreadable scene library before saving"
        );
        book.prune();
        crate::show::save(&path(), &book.bytes()?)?;
        self.book = book;
        Ok(())
    }
    fn merge(&mut self, incoming: Book) -> Result<usize> {
        let mut next = self.book.clone();
        let count = next.merge(incoming)?;
        self.commit(next)?;
        Ok(count)
    }
}

impl Desk {
    pub(crate) fn open_scenes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.scenes.is_some() {
            return;
        }
        let local = path();
        let result = local
            .try_exists()
            .map_err(anyhow::Error::from)
            .and_then(|yes| {
                if yes {
                    Book::load(&local)
                } else {
                    Ok(Book::default())
                }
            });
        let (book, error) = match result {
            Ok(book) => (book, None),
            Err(e) => (
                Book::default(),
                Some(format!("Cannot read {} • {e}", local.display())),
            ),
        };
        self.scenes = Some(State {
            book,
            error,
            draft: None,
            search: watched("", "Search scenes", w, cx),
            page: 0,
            offset: 0,
            confirm: false,
        });
    }
    pub(crate) fn check_scene_draft(&self, cx: &gpui::App) -> Result<()> {
        ensure!(
            !self.scenes.as_ref().is_some_and(|s| s.dirty(cx)),
            "Open Functions → Scenes and save or discard your changes before closing"
        );
        Ok(())
    }

    fn install_scene(&mut self, t: live::Take, targets: Vec<usize>) -> Result<()> {
        t.ready(self)?;

        for &i in &targets {
            if let Some(style) = &t.style {
                ensure!(
                    style.bounds(self.displays.window_size(i)).is_some(),
                    "Scene crop leaves no visible screen"
                );
            }
        }
        self.status = format!("Live • {} on {} output(s)", t.name, targets.len());
        self.screen.scenes.put(t, targets);

        Ok(())
    }

    // Never select, save, or discard an operator's private draft through the API.
    pub(crate) fn api_take_scene(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(!self.locked, "Output locked");
        self.open_scenes(w, cx);
        let state = self.scenes.as_ref().context("Scenes unavailable")?;
        ensure!(
            state.error.is_none() && !state.dirty(cx),
            "Resolve pending scene edits first"
        );
        let book = &state.book;
        let scene = book.scenes.get(key).context("Unknown scene")?;
        let t = scene.compile_with(key, book, &book.overlays)?;
        self.install_scene(t, scene.targets(self)?)
    }

    pub(crate) fn api_scene_list(&self) -> Result<V> {
        let state = self.scenes.as_ref().context("Scenes unavailable")?;
        ensure!(state.error.is_none(), "Cannot read saved scenes");
        Ok(V::Array(state.book.scenes.iter().map(|(key,scene)|{
            json!({"id":key,"name":scene.label(),"active":self.screen.scenes.contains(key),"bindings":scene.bindings})
        }).collect()))
    }
    pub(crate) fn scene_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        if matches!(a, Take | Clear(_)) {
            ensure!(!self.locked, "Unlock output first");
            if let Clear(i) = a {
                self.screen.scenes.release(i);
                self.status = "Scene cleared".into();
                return Ok(());
            }
            let s = self.scenes.as_ref().context("Open Scenes first")?;
            let d = s.draft.as_ref().context("Cue a scene")?;
            ensure!(!s.dirty(cx), "Save the scene before taking it");
            let t = d.compile(&s.book)?;
            return self.install_scene(t, d.targets(self)?);
        }
        match a {
            Import => {
                self.import_scenes(w, cx);
                return Ok(());
            }
            Export => {
                self.export_scenes(w, cx)?;
                return Ok(());
            }
            _ => (),
        }
        let s = self.scenes.as_mut().context("Open Scenes first")?;
        ensure!(s.error.is_none(), "Cannot edit an unreadable scene library");
        let confirmed = std::mem::take(&mut s.confirm);
        if matches!(a, New | Cue(_) | Duplicate | Delete(_)) {
            ensure!(!s.dirty(cx), "Save or discard the current scene first");
        }
        match a {
            Page(i) => s.page = i,
            Overlays(i) => s.offset = i,
            New => s.select(
                id(),
                Scene {
                    name: "New scene".into(),
                    ..Default::default()
                },
                w,
                cx,
            ),
            Cue(key) => {
                let v = s.book.scenes.get(&key).context("Missing scene")?.clone();
                s.select(key, v, w, cx);
            }
            Discard => s.draft = None,
            Duplicate => {
                let mut v = s.draft.as_ref().context("Cue a scene")?.scene.clone();
                v.name = format!("{} copy", v.label());
                v.extra.remove("id");
                s.select(id(), v, w, cx);
            }
            Delete(yes) => {
                let key = &s.draft.as_ref().context("Cue a scene")?.key;
                ensure!(
                    !self.screen.scenes.contains(key),
                    "Clear this live scene before deleting it"
                );
                if !yes {
                    s.confirm = true;
                    return Ok(());
                }
                ensure!(confirmed, "Confirm scene deletion first");
                let mut next = s.book.clone();
                next.scenes.remove(key);
                s.commit(next)?;
                s.draft = None;
            }
            Save => {
                let d = s.draft.as_ref().context("Cue a scene")?;
                let mut scene = d.scene.clone();
                scene.name = value(&d.name, cx).trim().to_string();
                ensure!(!scene.name.is_empty(), "Enter a name");
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_millis();
                scene.extra.insert("modified".into(), json!(stamp));
                let mut book = s.book.clone();
                let key = d.key.clone();
                book.scenes.insert(key.clone(), scene.clone());
                book.overlays.extend(d.cards.clone());
                s.commit(book)?;
                s.select(key, scene, w, cx);
                self.status = "Scene saved • Take to update the output".into();
            }
            _ => {
                let d = s.draft.as_mut().context("Cue a scene")?;
                d.preview.take();
                match a {
                    Bind(i) => toggle(
                        &mut d.scene.bindings,
                        &self.displays.register_scene_target(i)?,
                    ),
                    All => d.scene.bindings.clear(),
                    Add(i) => {
                        let mut card = self
                            .selection
                            .project
                            .overlays
                            .get(i)
                            .context("Overlay unavailable")?
                            .clone();
                        if let Some(existing) = s.book.overlays.get(&card.key)
                            && existing.source() != card.source()
                        {
                            card.key = id();
                        }
                        ensure!(
                            !d.scene.content.overlays.contains(&card.key),
                            "Already in scene"
                        );
                        d.scene.toggle_layer(&card.key)?;
                        d.cards.insert(card.key.clone(), card);
                    }
                    Remove(i) => {
                        let key = d
                            .scene
                            .content
                            .overlays
                            .get(i)
                            .context("Select a scene overlay")?
                            .clone();
                        d.scene.toggle_layer(&key)?;
                        d.cards.remove(&key);
                    }
                    Layer(i, delta) => d.scene.layer(i, delta)?,
                    Media(yes) => {
                        d.scene.content.media = if yes {
                            json!({"type":"camera","id":FEED,"name":"Live input"})
                        } else {
                            V::Null
                        }
                    }
                    Program(yes) => {
                        d.scene.content.style = if yes { PROGRAM.into() } else { String::new() };
                        d.scene.content.gpui_style = None;
                    }
                    Style(i) => {
                        d.scene.content.gpui_style = Some(self.displays.style(i)?);
                        d.scene.content.style = SNAPSHOT.into();
                    }
                    _ => unreachable!(),
                }
            }
        }
        Ok(())
    }

    fn import_scenes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open scenes or settings_synced.json".into()),
        });
        let executor = cx.background_executor().clone();
        cx.spawn_in(w, async move |this, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => {
                    executor.spawn(async move { Book::load(&paths[0]) }).await
                }
                Ok(Err(e)) => Err(e),
                _ => return,
            };
            let _ = this.update_in(cx, |d, _, cx| {
                d.status = match result
                    .and_then(|book| d.scenes.as_mut().context("Open Scenes first")?.merge(book))
                {
                    Ok(n) => {
                        format!("Imported {n} scene(s) • Check bindings and media before taking")
                    }
                    Err(e) => format!("Scenes • {e:#}"),
                };
                cx.notify();
            });
        })
        .detach();
    }
    fn export_scenes(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.check_scene_draft(cx)?;
        let s = self.scenes.as_ref().context("Open Scenes first")?;
        ensure!(!s.book.scenes.is_empty(), "Save a scene first");
        let bytes = s.book.bytes()?;
        let prompt = cx.prompt_for_new_path(
            &dirs::document_dir().unwrap_or_else(home),
            Some("Scenes.json"),
        );
        let executor = cx.background_executor().clone();
        cx.spawn_in(w, async move |this, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(mut p))) => {
                    executor
                        .spawn(async move {
                            if p.extension().is_none() {
                                p.set_extension("json");
                            }
                            ensure!(
                                !p.file_name().is_some_and(|s| s
                                    .to_string_lossy()
                                    .eq_ignore_ascii_case("settings_synced.json")),
                                "Export a new file, not FreeShow settings"
                            );
                            crate::show::save(&p, &bytes)?;
                            Ok::<_, anyhow::Error>(p)
                        })
                        .await
                }
                Ok(Err(e)) => Err(e),
                _ => return,
            };
            let _ = this.update_in(cx, |d, _, cx| {
                d.status = match result {
                    Ok(p) => format!("Saved {}", p.display()),
                    Err(e) => e.to_string(),
                };
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}
