//! Media and audio drawers use indices into the original project, even after a
//! search or sort. Build widgets only for the visible rows.
use super::*;
use crate::ui::button;
use gpui_component::input::InputEvent;
use std::{cell::RefCell, path::Path};
mod preview;
#[derive(Clone, Copy, Debug)]
pub enum Choice {
    Filter,
    Sort,
    Refresh,
}
#[derive(Default, PartialEq, Clone, Copy)]
enum Kind {
    #[default]
    All,
    Pictures,
    Movies,
}
impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All media",
            Self::Pictures => "Images",
            Self::Movies => "Videos",
        }
    }
    fn next(self) -> Self {
        match self {
            Self::All => Self::Pictures,
            Self::Pictures => Self::Movies,
            Self::Movies => Self::All,
        }
    }
}
type Rows = Arc<Vec<usize>>;
pub struct Browser {
    query: Field,
    _events: Subscription,
    kind: Kind,
    sorted: bool,
    hits: RefCell<Option<(bool, Rows)>>,
    scroll: UniformListScrollHandle,
    pictures: preview::Pictures,
}
fn label(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn matches(files: &[PathBuf], query: &str, kind: Kind, sorted: bool) -> Vec<usize> {
    let lower = query.to_lowercase();
    let mut result = files
        .iter()
        .enumerate()
        .filter_map(|(i, path)| {
            if !local_file(path)
                || (kind != Kind::All && video::video(path) != (kind == Kind::Movies))
            {
                return None;
            }
            if !lower.is_empty() {
                let name = path.to_string_lossy().to_lowercase();
                if !lower.split_whitespace().all(|q| name.contains(q)) {
                    return None;
                }
            }
            Some(i)
        })
        .collect::<Vec<_>>();
    if sorted {
        result.sort_by_cached_key(|&i| label(&files[i]).to_lowercase());
    }
    result
}
impl Browser {
    pub fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let query = field("", "Search files and folders", 1, w, cx);
        let events = cx.subscribe_in(&query, w, |d, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                d.media_browser.invalidate(true);
                cx.notify();
            }
        });
        Self {
            query,
            _events: events,
            kind: Kind::All,
            sorted: false,
            hits: RefCell::default(),
            scroll: UniformListScrollHandle::new(),
            pictures: Default::default(),
        }
    }
    pub fn invalidate(&mut self, restart: bool) {
        self.hits.get_mut().take();
        if restart {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
    }
    pub fn change(&mut self, choice: Choice, w: &mut Window) {
        match choice {
            Choice::Filter => self.kind = self.kind.next(),
            Choice::Sort => self.sorted = !self.sorted,
            Choice::Refresh => self.pictures.reset(w),
        }
        self.invalidate(true);
    }
    fn rows(&self, audio: bool, files: &[PathBuf], cx: &App) -> Rows {
        if let Some((sound, hits)) = &*self.hits.borrow()
            && *sound == audio
        {
            return hits.clone();
        }
        let hits = Arc::new(matches(
            files,
            &value(&self.query, cx),
            if audio { Kind::All } else { self.kind },
            self.sorted,
        ));
        self.hits.replace(Some((audio, hits.clone())));
        hits
    }
}
impl Desk {
    pub(super) fn media_drawer(
        &self,
        width: f32,
        h: f32,
        bar: Stateful<Div>,
        mut controls: Div,
        cx: &Context<Self>,
    ) -> Div {
        let b = &self.media_browser;
        let audio = self.drawer == "Audio";
        if audio {
            controls = controls.child(button(cx, "timer", "Metronome", Drawer("Metronome")));
        }
        let files = if audio {
            &self.project().audio
        } else {
            &self.project().media
        };
        let hits = b.rows(audio, files, cx);
        let panel = crate::theme::chrome(0x242832);
        let count = hits.len();
        controls = controls
            .child(button(
                cx,
                "import",
                if audio { "Add audio" } else { "Add media" },
                Open(if audio { "Audio" } else { "Media" }),
            ))
            .child(button(
                cx,
                "folder",
                "Add folder",
                Open(if audio {
                    "Audio folder"
                } else {
                    "Media folder"
                }),
            ))
            .child(div().w(px(185.)).flex_none().child(Input::new(&b.query)))
            .child(format!("{count} / {}", files.len()))
            .when(!audio, |d| {
                d.child(button(cx, "", b.kind.label(), Browse(Choice::Filter)))
            })
            .child(button(
                cx,
                "",
                if b.sorted { "A–Z" } else { "Added" },
                Browse(Choice::Sort),
            ))
            .child(button(cx, "refresh", "", Browse(Choice::Refresh)));
        if audio {
            controls = controls
                .child(button(cx, "audio", "Playlists", Page("Playlists")))
                .child(button(cx, "audio", "Streams", Page("Streams")))
                .child(button(cx, "stop", "Stop", Clear("Audio")));
            if let Some(a) = &self.player.0 {
                controls = controls.child(if a.streaming() {
                    self.stream_transport(cx)
                } else {
                    self.transport(false, a.status(), cx)
                });
            }
        } else {
            controls = controls
                .child(button(cx, "close", "Remove background", Image(None)))
                .child(button(cx, "stop", "Stop video", Motion(None)));
            if let Some(v) = &self.decoder {
                controls = controls.child(self.transport(true, v.0.status(), cx));
            }
        }
        let tray = col()
            .flex_none()
            .h(px(h))
            .bg(panel)
            .child(bar)
            .child(controls.id("asset-controls").overflow_x_scroll());
        if count == 0 {
            return tray.child(div().p_3().child(if files.is_empty() {
                "Add files or a folder to this project."
            } else {
                "No matching local files."
            }));
        }
        let cols = if audio {
            1
        } else {
            ((width - 16.) / 184.).floor().max(1.) as usize
        };
        let results = uniform_list(
            if audio { "audio-files" } else { "media-files" },
            count.div_ceil(cols),
            cx.processor(move |desk, range: std::ops::Range<usize>, w, cx| {
                range
                    .map(|n| {
                        let mut line = row().gap_2().px_2().h(px(if audio { 36. } else { 110. }));
                        for &i in &hits[n * cols..((n + 1) * cols).min(count)] {
                            let files = if audio {
                                &desk.selection.project.audio
                            } else {
                                &desk.selection.project.media
                            };
                            let Some(path) = files.get(i) else { continue };
                            let name = label(path);
                            if audio {
                                line = line
                                    .child(button(
                                        cx,
                                        "add",
                                        "Attach to slide",
                                        Attach(bindings::Binding::Audio(Some(i))),
                                    ))
                                    .child(
                                        button(cx, "play", name, Audio(i))
                                            .justify_start()
                                            .max_w(px((width - 180.).max(110.))),
                                    );
                            } else if video::video(path) {
                                line = line.child(
                                    col()
                                        .flex_none()
                                        .w(px(176.))
                                        .h(px(102.))
                                        .gap_1()
                                        .bg(theme::chrome(0x191923))
                                        .child(
                                            button(
                                                cx,
                                                "play",
                                                format!("Live • {name}"),
                                                Motion(Some(i)),
                                            )
                                            .w_full()
                                            .h(px(60.)),
                                        )
                                        .child(
                                            row()
                                                .justify_between()
                                                .child(
                                                    button(
                                                        cx,
                                                        "",
                                                        "Background",
                                                        Attach(bindings::Binding::Video(i, true)),
                                                    )
                                                    .px_1(),
                                                )
                                                .child(
                                                    button(
                                                        cx,
                                                        "",
                                                        "Item",
                                                        Cmd::Crop(crate::crop::Action::Add(
                                                            path.clone(),
                                                        )),
                                                    )
                                                    .px_1(),
                                                )
                                                .child(
                                                    button(
                                                        cx,
                                                        "",
                                                        "Clip",
                                                        Attach(bindings::Binding::Video(i, false)),
                                                    )
                                                    .px_1(),
                                                ),
                                        ),
                                );
                            } else {
                                let preview = desk.media_browser.pictures.get(path, w, cx);
                                let content = match preview {
                                    Ok(Some(im)) => img(im)
                                        .w(px(172.))
                                        .h(px(77.))
                                        .object_fit(ObjectFit::Cover)
                                        .into_any_element(),
                                    Ok(None) => div().h(px(77.)).child("…").into_any_element(),
                                    Err(_) => {
                                        div().h(px(77.)).child("No preview").into_any_element()
                                    }
                                };
                                line = line.child(
                                    col()
                                        .w(px(176.))
                                        .flex_none()
                                        .child(
                                            button(cx, "", "", Image(Some(i)))
                                                .px_0()
                                                .w_full()
                                                .h(px(77.))
                                                .overflow_hidden()
                                                .child(content),
                                        )
                                        .child(
                                            row()
                                                .w_full()
                                                .child(
                                                    div().flex_1().min_w_0().truncate().child(name),
                                                )
                                                .child(
                                                    button(
                                                        cx,
                                                        "add",
                                                        "Item",
                                                        Cmd::Crop(crate::crop::Action::Add(
                                                            path.clone(),
                                                        )),
                                                    )
                                                    .px_1()
                                                    .h(px(26.)),
                                                ),
                                        ),
                                );
                            }
                        }
                        line
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(b.scroll.clone())
        .flex_1();
        tray.child(results)
    }
}
#[cfg(test)]
mod tests {
    use super::{Kind, PathBuf, matches};
    #[test]
    fn sorting_and_combined_terms_keep_source_positions() {
        let files = [
            "/data/sun/Orange.PNG",
            "/data/winter/Orange.JPEG",
            "//blocked/example.png",
            "/data/sun/Dawn.MP4",
            "/data/sun/Blue.png",
        ];
        let paths = files.map(PathBuf::from);
        assert_eq!(matches(&paths, "sun ORA", Kind::All, false), [0]);
        assert_eq!(matches(&paths, "", Kind::Movies, true), [3]);
        assert_eq!(matches(&paths, "", Kind::Pictures, true), [4, 1, 0]);
        assert_eq!(matches(&paths, "", Kind::All, false), [0, 1, 3, 4]);
    }
}
