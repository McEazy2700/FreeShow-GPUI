//! Only the local GPUI operator can grant playback. Listing candidate
//! paths inside this panel performs no IO and no network requests.
use super::{Desk, Kind, Source, files};
use crate::{col, row, theme::chrome};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, SharedString, Stateful, Window, div, prelude::*, px, rgb};
use std::path::PathBuf;
const PAGE: usize = 6;

#[derive(Copy, Clone, PartialEq)]
pub(super) enum Category {
    Audio,
    Media,
    Playlists,
    Allowed,
}
use Category::*;

#[derive(Clone)]
enum Op {
    Tab(Option<Category>),
    Page(usize),
    File(PathBuf, bool),
    Playlist(String),
    Confirm(Source),
    Revoke(String),
    Reset,
}
fn action(cx: &Context<Desk>, i: usize, label: &'static str, op: Op) -> Stateful<Div> {
    let color = match &op {
        Op::Confirm(_) => 0x27604c,
        Op::Revoke(_) | Op::Reset => 0x882c50,
        _ => 0x343c4e,
    };
    let button = row()
        .id(SharedString::from(format!("api-playback-{label}-{i}")))
        .flex_none()
        .h(px(28.))
        .px_2()
        .cursor_pointer()
        .rounded_sm()
        .bg(rgb(color))
        .hover(|b| b.bg(chrome(0x536079)))
        .child(label)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            let result = d.api_review(op.clone(), w, cx);
            if let Err(error) = result {
                d.api.playback.notice = error.to_string();
            }
            cx.notify();
        }));
    // The private Xvfb exercise uses real XTest input without taking
    // screenshots of the API panel. No paths or operator input are logged.
    #[cfg(debug_assertions)]
    let button = if std::env::var_os("FREESHOW_PLAYBACK_TEST").is_some_and(|v| v == "1") {
        button.relative().child(
            gpui::canvas(
                move |bounds, _, _| {
                    let center = bounds.center();
                    let x = f32::from(center.x).round() as i32;
                    let y = f32::from(center.y).round() as i32;
                    eprintln!("PlaybackButton {label} {i} {x} {y}");
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    } else {
        button
    };
    button
}

fn line() -> Div {
    row().gap_2().flex_wrap().flex_none()
}
fn navigation(cx: &Context<Desk>, index: usize, total: usize) -> Div {
    line()
        .when(index > 0, |v| {
            v.child(action(cx, 0, "Previous", Op::Page(index.saturating_sub(1))))
        })
        .child(format!(
            "{}–{} of {total}",
            index * PAGE + 1,
            ((index + 1) * PAGE).min(total)
        ))
        .when((index + 1) * PAGE < total, |v| {
            v.child(action(cx, 0, "Next", Op::Page(index + 1)))
        })
}
fn name(text: String) -> Div {
    div().flex_1().min_w_0().truncate().child(text)
}

impl Desk {
    fn api_review(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        ensure!(self.api_running(), "Start the local API first");
        let access = &mut self.api.playback;
        access.notice.clear();
        match op {
            Op::Tab(tab) => {
                access.category = tab;
                access.page = 0;
                access.review = None;
                access.pending = None;
            }
            Op::Page(i) => access.page = i,
            Op::Reset => self.api.playback = Default::default(),
            Op::Revoke(id) => {
                access.grants.retain(|g| g.key != id);
                access.page = 0;
                access.notice = "Permission removed. Existing playback continues.".into()
            }
            Op::File(path, audio) => {
                access.review = Some(Source::file(path, audio)?);
                access.page = 0;
            }
            Op::Playlist(id) => {
                let list = self.audio.lists.get(&id).context("Playlist unavailable")?;
                access.review = Some(Source::playlist(&id, list)?);
                access.page = 0;
            }
            Op::Confirm(source) => {
                ensure!(
                    !self.locked && self.page == "API" && access.pending.is_none(),
                    "Unlock and wait for the current review"
                );
                ensure!(
                    access.review.as_ref() == Some(&source)
                        && source.current(&self.selection.project, &self.audio.lists),
                    "Review changed"
                );
                access.can_add(&source)?;
                let ticket = crate::id();
                access.pending = Some(ticket.clone());
                let generation = self.api_generation();
                let task = cx
                    .background_executor()
                    .spawn(async move { source.validate() });
                cx.spawn_in(w, async move |this, cx| {
                    let result = task.await;
                    let _ = this.update_in(cx, |desk, _, cx| {
                        if generation != desk.api_generation()
                            || desk.api.playback.pending.as_ref() != Some(&ticket)
                        {
                            return;
                        }
                        let access = &mut desk.api.playback;
                        access.pending = None;
                        let result = result.and_then(|grant| {
                            ensure!(
                                !desk.locked
                                    && desk.page == "API"
                                    && access.review.as_ref() == Some(&grant.source),
                                "Review cancelled"
                            );
                            access.add(grant, &desk.selection.project, &desk.audio.lists)
                        });
                        access.notice = match result {
                            Ok(()) => {
                                access.review = None;
                                access.page = 0;
                                "Allowed until Stop API or Revoke.".into()
                            }
                            Err(e) => format!("Could not allow playback • {e}"),
                        };
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        Ok(())
    }

    pub(crate) fn playback_panel(&self, cx: &Context<Self>) -> Div {
        let access = &self.api.playback;
        let count = access.grants.len();
        let mut view = col()
            .gap_2()
            .p_2()
            .flex_none()
            .rounded_sm()
            .bg(chrome(0x202532))
            .child(
                line()
                    .child(format!("Remote playback • {count} allowed"))
                    .when(access.category.is_none(), |v| {
                        v.child(action(cx, 0, "Review playback", Op::Tab(Some(Audio))))
                    })
                    .when(access.category.is_some(), |v| {
                        v.child(action(cx, 0, "Close review", Op::Tab(None)))
                    })
                    .when(count > 0, |v| {
                        v.child(action(cx, 0, "Revoke all", Op::Reset))
                    }),
            );
        if !access.notice.is_empty() {
            view = view.child(
                div()
                    .text_color(chrome(0xffbbdb))
                    .child(access.notice.clone()),
            );
        }
        let Some(category) = access.category else {
            return view;
        };
        let mut tabs = line();
        for (tab, label) in [
            (Audio, "Audio files"),
            (Media, "Media files"),
            (Playlists, "Saved playlists"),
            (Allowed, "Allowed items"),
        ] {
            tabs = tabs.child(
                action(cx, 0, label, Op::Tab(Some(tab)))
                    .when(category == tab, |b| b.bg(chrome(0x72406f))),
            );
        }
        view = view.child(tabs);
        if let Some(source) = &access.review {
            view=view.child("Anyone connected to this API can start this item and see its name. Check the local files before allowing playback.");
            let mut last = true;
            match source {
                Source::File { path, kind } => {
                    view = view
                        .child(match kind {
                            Kind::Audio => "Plays through Main and replaces the current track.",
                            Kind::Image => "Replaces the live background with the first frame.",
                            Kind::Video => {
                                "Replaces the live background. Clients may unmute the video."
                            }
                        })
                        .child(path.display().to_string());
                }
                Source::List { saved, .. } => {
                    view = view.child(format!(
                        "{} • Either deck • {} tracks",
                        saved.name,
                        saved.songs.len()
                    ));
                    let page = access.page;
                    for i in page * PAGE..((page + 1) * PAGE).min(saved.songs.len()) {
                        if let Ok(path) = files::reviewed_track(saved, i) {
                            view = view.child(format!("{}   {}", i + 1, path.display()));
                        }
                    }
                    last = (page + 1) * PAGE >= saved.songs.len();
                    if saved.songs.len() > PAGE {
                        view = view.child(navigation(cx, page, saved.songs.len()))
                    }
                }
            }
            let mut buttons = line().child(action(cx, 0, "Cancel", Op::Tab(Some(category))));
            if access.pending.is_some() {
                buttons = buttons.child("Checking local files…");
            } else if last {
                buttons =
                    buttons.child(action(cx, 0, "Allow playback", Op::Confirm(source.clone())));
            }
            return view.child(buttons);
        }
        let data = &self.selection.project;
        let total = match category {
            Audio => data.audio.len(),
            Media => data.media.len(),
            Playlists => self.audio.lists.len(),
            Allowed => access.grants.len(),
        };
        if total == 0 {
            return view.child("No entries in this category");
        }
        let page = access.page.min(total.saturating_sub(1) / PAGE);
        let rows = page * PAGE..((page + 1) * PAGE).min(total);
        for i in rows {
            let mut entry = line();
            match category {
                Audio | Media => {
                    let path = if category == Audio {
                        &data.audio[i]
                    } else {
                        &data.media[i]
                    };
                    let grant=access.grants.iter().find(|g|matches!(&g.source,Source::File{path:p,kind} if p==path && (*kind==Kind::Audio)==(category==Audio)));
                    entry = entry.child(name(super::super::model::filename(path)));
                    if let Some(g) = grant {
                        entry = entry.child(action(cx, i, "Revoke", Op::Revoke(g.key.clone())))
                    } else {
                        entry = entry.child(action(
                            cx,
                            i,
                            "Inspect",
                            Op::File(path.clone(), category == Audio),
                        ))
                    }
                }
                Playlists => {
                    if let Some((id, list)) = self.audio.lists.iter().nth(i) {
                        entry = entry.child(name(format!(
                            "{}  •  {} tracks",
                            list.name,
                            list.songs.len()
                        )));
                        if access.list_allowed(id, list) {
                            entry = entry.child(action(cx, i, "Revoke", Op::Revoke(id.clone())))
                        } else {
                            entry = entry.child(action(cx, i, "Inspect", Op::Playlist(id.clone())))
                        }
                    }
                }
                Allowed => {
                    let grant = &access.grants[i];
                    let item = match &grant.source {
                        Source::File { path, .. } => path.display().to_string(),
                        Source::List { saved, .. } => saved.name.clone(),
                    };
                    let stale = !grant.source.current(data, &self.audio.lists);
                    entry = entry
                        .child(name(if stale {
                            format!("Unavailable • {item}")
                        } else {
                            item
                        }))
                        .child(action(cx, i, "Revoke", Op::Revoke(grant.key.clone())));
                }
            }
            view = view.child(entry);
        }
        if total > PAGE {
            view = view.child(navigation(cx, page, total))
        }
        view
    }
}
