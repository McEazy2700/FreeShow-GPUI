//! Open or import a playlist without replacing either deck's live snapshot.
use super::{
    Button, Desk, Library, Playlist,
    interchange::{self, Preview},
    panel::{button, line, note},
};
use crate::{col, row};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, PathPromptOptions, Window, div, prelude::*, px};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub(super) enum Action {
    Open,
    Close,
    Choose(usize),
    Load,
    Export,
    Pick(isize),
    Page(isize),
    Back,
    Confirm,
}
use Action::*;

const PAGE: usize = 10;

fn track_count(list: &Playlist) -> String {
    match list.songs.len() {
        1 => "1 track".into(),
        n => format!("{n} tracks"),
    }
}

#[derive(Default)]
pub(super) struct Browser {
    job: Option<Arc<()>>,
    preview: Option<Preview>,
    index: usize,
    page: usize,
    message: String,
}
impl Browser {
    fn busy(&mut self) -> Arc<()> {
        let token = Arc::new(());
        self.job = Some(token.clone());
        self.message.clear();
        token
    }
    fn done(&mut self, token: &Arc<()>) -> bool {
        if self.job.as_ref().is_some_and(|t| Arc::ptr_eq(t, token)) {
            self.job = None;
            return true;
        }
        false
    }
    pub(super) fn view(&self, a: &Library, cx: &Context<Desk>) -> Div {
        let btn = |label, cmd| button(cx, label, Button::Browse(cmd));
        let mut page = col().flex_none().gap_2();
        if self.job.is_some() {
            return page.child(note("Working on local playlist…"));
        }
        if !self.message.is_empty() {
            page = page.child(note(self.message.clone()));
        }
        let (count, begin) = if let Some(preview) = &self.preview {
            let list = &preview.lists[self.index];
            page = page
                .child(
                    line()
                        .child(btn("Back", Back))
                        .child(btn("‹", Pick(-1)))
                        .child(format!("{} / {}", self.index + 1, preview.lists.len()))
                        .child(btn("›", Pick(1)))
                        .child(btn("Import as new", Confirm)),
                )
                .child(format!(
                    "{}  •  {}  •  {}%  •  {}s crossfade",
                    list.name,
                    track_count(list),
                    list.level(),
                    list.crossfade
                ));
            page = page.child(note(
                "Import checks each file and saves a new list. Playback stays unchanged.",
            ));
            if preview.rejected > 0 {
                page = page.child(note(format!(
                    "Excluded invalid or non-local playlists • {}",
                    preview.rejected
                )));
            }
            let begin = self.page * PAGE;
            for (i, path) in list.songs.iter().enumerate().skip(begin).take(PAGE) {
                page = page.child(
                    col()
                        .flex_none()
                        .child(format!("{}  {}", i + 1, list.title(i)))
                        .child(note(
                            path.display()
                                .to_string()
                                .chars()
                                .collect::<Vec<_>>()
                                .chunks(52)
                                .map(|line| line.iter().collect::<String>())
                                .collect::<Vec<_>>()
                                .join("\n"),
                        )),
                );
            }
            (list.songs.len(), begin)
        } else {
            page = page
                .child(
                    line()
                        .child(btn("Import playlist", Load))
                        .child(btn("Export M3U8", Export)),
                )
                .child(note(
                    "Import a local UTF-8 M3U, M3U8 or FreeShow settings_synced.json file.",
                ));
            page = page.child(note(format!(
                "Export “{}” with saved names and original paths only. Outside paths are absolute. Effects, trims and playback settings stay here.",
                a.current().name
            )));
            let mut rows = a.lists.iter().enumerate().collect::<Vec<_>>();
            rows.sort_by_cached_key(|(_, (_, p))| p.name.to_lowercase());
            let begin = self.page * PAGE;
            for (i, (key, p)) in rows.into_iter().skip(begin).take(PAGE) {
                page = page.child(
                    row()
                        .flex_none()
                        .gap_2()
                        .child(btn(
                            if *key == a.key { "Current" } else { "Open" },
                            Choose(i),
                        ))
                        .child(div().min_w_0().flex_1().truncate().child(p.name.clone()))
                        .child(note(track_count(p))),
                );
            }
            (a.lists.len(), begin)
        };
        if count > PAGE {
            page = page.child(
                line()
                    .child(btn("Previous", Page(-1)))
                    .child(format!(
                        "{}–{} / {}",
                        begin + 1,
                        (begin + PAGE).min(count),
                        count
                    ))
                    .child(btn("Next", Page(1))),
            );
        }
        page.pb(px(8.))
    }
}

impl Library {
    fn accept_playlist(
        &mut self,
        list: Playlist,
        w: &mut Window,
        cx: &mut Context<Desk>,
    ) -> Result<()> {
        let mut lists = self.lists.clone();
        let key = crate::show::id();
        ensure!(!lists.contains_key(&key), "Playlist identifier in use");
        lists.insert(key.clone(), list);
        self.save(lists, key)?;
        self.refresh(w, cx);
        self.browser = None;
        Ok(())
    }
}

impl Desk {
    pub(super) fn browse_playlists(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let a = &mut self.audio;
        if matches!(action, Open | Close) {
            a.browser = matches!(action, Open).then(Browser::default);
            return Ok(());
        }
        let browser = a.browser.as_mut().context("Open playlist browser")?;
        ensure!(browser.job.is_none(), "Finish the pending operation first");
        match action {
            Open | Close => unreachable!(),
            Back => *browser = Browser::default(),
            Choose(index) => {
                let key = a
                    .lists
                    .keys()
                    .nth(index)
                    .context("Missing playlist")?
                    .clone();
                if a.key != key {
                    a.key = key;
                    a.refresh(w, cx);
                }
                a.browser = None;
            }
            Pick(n) => {
                let len = browser.preview.as_ref().context("No preview")?.lists.len();
                browser.index = (browser.index as isize + n).rem_euclid(len as isize) as usize;
                browser.page = 0;
                browser.message.clear();
            }
            Page(n) => {
                let count = browser
                    .preview
                    .as_ref()
                    .map_or(a.lists.len(), |p| p.lists[browser.index].songs.len());
                browser.page = browser
                    .page
                    .saturating_add_signed(n)
                    .min(count.saturating_sub(1) / PAGE);
            }
            Load => {
                let token = browser.busy();
                let prompt = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Preview M3U, M3U8 or FreeShow settings".into()),
                });
                let exec = cx.background_executor().clone();
                cx.spawn_in(w, async move |this, cx| {
                    let result = match prompt.await {
                        Ok(Ok(Some(paths))) => {
                            exec.spawn(async move {
                                interchange::load(paths.first().context("Missing playlist path")?)
                                    .map(Some)
                            })
                            .await
                        }
                        Ok(Err(e)) => Err(e),
                        _ => Ok(None),
                    };
                    let _ = this.update_in(cx, |d, _, cx| {
                        if let Some(b) = d.audio.browser.as_mut()
                            && b.done(&token)
                        {
                            match result {
                                Ok(Some(preview)) => {
                                    *b = Browser {
                                        preview: Some(preview),
                                        ..Browser::default()
                                    }
                                }
                                Ok(None) => {}
                                Err(e) => b.message = format!("Import failed • {e:#}"),
                            }
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Confirm => {
                ensure!(!self.locked, "Unlock output before importing");
                let list =
                    browser.preview.as_ref().context("No preview")?.lists[browser.index].clone();
                let token = browser.busy();
                let job = cx
                    .background_executor()
                    .spawn(async move { interchange::verify(&list).map(|_| list) });
                cx.spawn_in(w, async move |this, cx| {
                    let result = job.await;
                    let _ = this.update_in(cx, |d, w, cx| {
                        if !d.audio.browser.as_mut().is_some_and(|b| b.done(&token)) {
                            return;
                        }
                        let accepted = result.and_then(|list| {
                            ensure!(!d.locked, "Unlock output before importing");
                            d.audio.accept_playlist(list, w, cx)
                        });
                        match accepted {
                            Err(e) => {
                                if let Some(b) = d.audio.browser.as_mut() {
                                    b.message = format!("Import failed • {e:#}")
                                }
                            }
                            Ok(()) => d.status = "Saved a new playlist. Playback unchanged.".into(),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Export => {
                let token = browser.busy();
                let list = a.current().clone();
                let prompt = cx.prompt_for_new_path(
                    &dirs::document_dir().unwrap_or_else(crate::home),
                    Some("Playlist.m3u8"),
                );
                let exec = cx.background_executor().clone();
                cx.spawn_in(w, async move |this, cx| {
                    let result = match prompt.await {
                        Ok(Ok(Some(path))) => {
                            exec.spawn(async move {
                                interchange::export(path, &list)
                                    .map(|_| "Exported local playlist references.")
                            })
                            .await
                        }
                        Ok(Err(e)) => Err(e),
                        _ => Ok(""),
                    };
                    let _ = this.update_in(cx, |d, _, cx| {
                        let message =
                            result.map_or_else(|e| format!("Export failed • {e:#}"), str::to_owned);
                        if let Some(b) = d.audio.browser.as_mut()
                            && b.done(&token)
                        {
                            b.message = message;
                        } else {
                            d.status = message;
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
impl Desk {
    pub(super) fn exercise_playlist_browser(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let original = self.audio.key.clone();
        let source = self.audio.current().songs[0].clone();
        let path = source.with_extension("m3u8");
        interchange::export(path.clone(), self.audio.current()).unwrap();
        let preview = interchange::load(&path).unwrap();
        let duplicate = preview.lists[0].clone();
        assert_eq!(duplicate.songs, self.audio.current().songs);
        self.playlist_action(Button::Browse(Open), w, cx).unwrap();
        self.audio.browser.as_mut().unwrap().preview = Some(preview);
        self.playlist_action(Button::Browse(Pick(1)), w, cx)
            .unwrap();
        let token = self.audio.browser.as_mut().unwrap().busy();
        self.playlist_action(Button::Browse(Close), w, cx).unwrap();
        self.playlist_action(Button::Browse(Open), w, cx).unwrap();
        assert!(!self.audio.browser.as_mut().unwrap().done(&token));
        assert_eq!(original, self.audio.key);
        interchange::verify(&duplicate).unwrap();
        self.audio.accept_playlist(duplicate, w, cx).unwrap();
        assert_ne!(self.audio.key, original);
        let saved = super::read().unwrap();
        assert_eq!(saved[&original].songs, saved[&self.audio.key].songs);
        assert!(!self.player.1.running());
        for action in [Button::Delete, Button::Delete, Button::Browse(Open)] {
            self.playlist_action(action, w, cx).unwrap();
        }
        let at = self
            .audio
            .lists
            .keys()
            .position(|k| k == &original)
            .unwrap();
        self.playlist_action(Button::Browse(Choose(at)), w, cx)
            .unwrap();
        assert_eq!(original, self.audio.key);
    }
}
