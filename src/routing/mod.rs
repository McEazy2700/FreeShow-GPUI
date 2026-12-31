//! Local-only audio outputs. Active sessions own a snapshot of their route,
//! including both sides of playlist transitions. No project can change it.
use super::*;
use anyhow::Context as _;
use freeshow_media::Endpoint;
use std::{io::Read, path::Path};

#[cfg(test)]
mod tests;

const TARGETS: [&str; 4] = ["Audio", "Video", "Playlist A", "Playlist B"];
const KEYS: [&str; 4] = ["audio", "video", "deck_a", "deck_b"];
const LIMIT: usize = 128 * 1024;
const DEFAULT: &str = "Follow system default";

#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct Routes([Option<Endpoint>; 4]);

impl Routes {
    fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= LIMIT, "Audio settings are too large");
        let doc: V = serde_json::from_slice(bytes)?;
        ensure!(doc["version"] == 1, "Unsupported audio settings");
        let mut result = Self::default();
        for (i, key) in KEYS.iter().enumerate() {
            let row = doc.get(*key).context("Incomplete audio settings")?;
            if !row.is_null() {
                result.0[i] = Some(Endpoint::new(
                    string(&row["id"]).to_owned(),
                    string(&row["name"]).to_owned(),
                )?);
            }
        }
        Ok(result)
    }
    fn load(path: &Path) -> Result<Self> {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
        Self::decode(&bytes)
    }
    fn save(&self, path: &Path) -> Result<()> {
        let mut doc = json!({"version":1});
        for (key, pin) in KEYS.iter().zip(&self.0) {
            doc[*key] = pin
                .as_ref()
                .map(|pin| json!({"id":pin.id(),"name":pin.name()}))
                .unwrap_or(V::Null);
        }
        save(path, &serde_json::to_vec_pretty(&doc)?)
    }
}

#[derive(Clone)]
enum Action {
    Target(usize),
    Assign(usize, Option<Endpoint>),
    Scan,
    Reset,
}

#[derive(Default)]
pub(super) struct Panel {
    routes: Routes,
    selected: usize,
    devices: Option<Vec<Endpoint>>,
    scanning: bool,
    notice: String,
    load_error: Option<String>,
    confirm: bool,
}
impl Panel {
    pub(super) fn new() -> Self {
        Self::load(&home().join("audioOutputs.json"))
    }
    fn load(path: &Path) -> Self {
        match Routes::load(path) {
            Ok(routes) => Self {
                routes,
                ..Default::default()
            },
            Err(e) => Self {
                load_error: Some(e.to_string()),
                ..Default::default()
            },
        }
    }
    fn get(&self, slot: usize) -> Result<Option<Endpoint>> {
        ensure!(
            self.load_error.is_none(),
            "Audio settings unreadable. Check Settings → Audio outputs."
        );
        self.routes
            .0
            .get(slot)
            .cloned()
            .context("Unknown audio output")
    }
    pub(super) fn video(&self) -> Result<Option<Endpoint>> {
        self.get(1)
    }
    pub(super) fn audio(&self) -> Result<Option<Endpoint>> {
        self.get(0)
    }
    pub(super) fn deck(&self, n: usize) -> Result<Option<Endpoint>> {
        self.get(n.saturating_add(2))
    }
    fn finish(&mut self, result: Result<Vec<Endpoint>>) {
        self.scanning = false;
        self.devices = match result {
            Ok(devices) => {
                self.notice = if devices.is_empty() {
                    "No selectable devices were reported. Check your audio connections and scan again.".into()
                } else {
                    format!("{} available", devices.len())
                };
                Some(devices)
            }
            Err(e) => {
                self.notice = format!("Device scan failed • {e}");
                None
            }
        }
    }
    fn find(&self, pin: &Endpoint) -> Option<&Endpoint> {
        self.devices.as_ref()?.iter().find(|d| d.id() == pin.id())
    }
    fn label(&self, d: &Endpoint) -> String {
        if self.devices.as_ref().is_some_and(|list| {
            list.iter()
                .any(|other| other.name() == d.name() && other.id() != d.id())
        }) {
            format!("{}   •   {}", d.name(), d.id())
        } else {
            d.name().to_owned()
        }
    }
    fn caption(&self, i: usize) -> (String, bool) {
        let Some(pin) = &self.routes.0[i] else {
            return (DEFAULT.into(), false);
        };
        if let Some(d) = self.find(pin) {
            return (self.label(d), false);
        }
        if self.devices.is_some() && !self.scanning {
            return (format!("Missing • {}", pin.name()), true);
        }
        (pin.name().into(), false)
    }
    fn apply(&mut self, action: Action, locked: bool, path: &Path) -> Result<()> {
        let mut routes = self.routes.clone();
        match action {
            Action::Target(n) => {
                ensure!(n < TARGETS.len(), "Unknown audio source");
                self.selected = n;
                return Ok(());
            }
            Action::Assign(n, device) => {
                ensure!(!locked, "Unlock output before changing audio devices");
                ensure!(
                    self.load_error.is_none() && n == self.selected && n < TARGETS.len(),
                    "Select a source first"
                );
                if let Some(pin) = &device {
                    ensure!(
                        !self.scanning && self.find(pin) == Some(pin),
                        "Device list changed. Scan again."
                    );
                }
                routes.0[n] = device;
            }
            Action::Reset => {
                ensure!(!locked && self.load_error.is_some(), "Unlock output first");
                if !self.confirm {
                    self.confirm = true;
                    return Ok(());
                }
                routes = Routes::default();
            }
            Action::Scan => return Ok(()),
        }
        // Publish only after the atomic preferences write succeeds.
        routes.save(path)?;
        self.routes = routes;
        self.load_error = None;
        self.confirm = false;
        self.notice = "Saved • Changes apply to new playback".into();
        Ok(())
    }
}

fn button(
    cx: &Context<Desk>,
    key: impl Into<SharedString>,
    text: impl crate::locale::ButtonLabel,
    action: Action,
    selected: bool,
) -> Stateful<Div> {
    let key: SharedString = key.into();
    let text: SharedString = text.localized();
    row()
        .id(key)
        .h(px(32.))
        .rounded_sm()
        .px_2()
        .flex_none()
        .gap_2()
        .bg(theme::chrome(if selected { 0x752556 } else { 0x30384a }))
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover(false)))
        .child(div().min_w_0().truncate().child(text))
        .on_click(cx.listener(move |d, _, w, cx| {
            if d.page != "Routing" {
                return;
            }
            w.focus(&d.focus);
            if matches!(action, Action::Scan) {
                d.scan_outputs(cx);
            } else if let Err(e) =
                d.routing
                    .apply(action.clone(), d.locked, &home().join("audioOutputs.json"))
            {
                d.routing.notice = e.to_string();
            }
            cx.notify();
        }))
}

impl Desk {
    pub(super) fn scan_outputs(&mut self, cx: &mut Context<Self>) {
        if self.routing.scanning {
            return;
        }
        self.routing.scanning = true;
        let (tx, rx) = futures::channel::oneshot::channel();
        // WinRT enumeration must not block the UI or initialize an apartment
        // on an arbitrary GPUI worker. Only one OS scan may run at once.
        if let Err(e) = std::thread::Builder::new()
            .name("freeshow-audio-outputs".into())
            .spawn(move || {
                let _ = tx.send(freeshow_media::outputs());
            })
        {
            self.routing.finish(Err(e.into()));
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = rx.await.context("Device scan interrupted").and_then(|r| r);
            let _ = this.update(cx, |desk, cx| {
                desk.routing.finish(result);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn routing_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let p = &self.routing;
        let mut list = col().id("routing-panel").size_full().overflow_y_scroll().p_3().gap_2().text_sm()
            .child(row().flex_none().gap_2()
                .child(ui::button(cx,"back","Settings",Page("Settings")))
                .child(div().flex_1().font_weight(FontWeight::BOLD).child("Audio outputs"))
                .child(button(cx,"route-scan","Refresh",Action::Scan,false)))
            .child("Choose a source, then an output. Changes apply when you start playback. Running playlists keep their output across tracks.")
            .child(div().text_color(rgb(0xffcf91)).child(if p.scanning {"Finding audio devices…".into()} else {p.notice.clone()}));
        if let Some(err) = &p.load_error {
            return main.child(
                list.child(format!(
                    "Audio settings could not be read. New playback is blocked. {err}"
                ))
                .child(button(
                    cx,
                    "route-reset",
                    if p.confirm {
                        "Confirm replacement of unreadable settings"
                    } else {
                        "Reset to system defaults…"
                    },
                    Action::Reset,
                    false,
                )),
            );
        }
        for (i, label) in TARGETS.iter().enumerate() {
            let (name, missing) = p.caption(i);
            let line = button(
                cx,
                format!("route-target-{i}"),
                *label,
                Action::Target(i),
                p.selected == i,
            )
            .child(div().flex_1())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(missing, |s| s.text_color(rgb(0xffb08c)))
                    .child(name),
            );
            list = list.child(line);
        }
        let source = p.selected;
        let pin = &p.routes.0[source];
        list = list
            .child(
                div()
                    .mt_2()
                    .font_weight(FontWeight::BOLD)
                    .child(format!("Output for {}", TARGETS[source])),
            )
            .child(button(
                cx,
                "route-default",
                DEFAULT,
                Action::Assign(source, None),
                pin.is_none(),
            ));
        if let Some(devices) = &p.devices {
            for (i, d) in devices.iter().enumerate() {
                let label = p.label(d);
                list = list.child(button(
                    cx,
                    format!("route-device-{i}"),
                    label,
                    Action::Assign(source, Some(d.clone())),
                    pin.as_ref().is_some_and(|p| p.id() == d.id()),
                ));
            }
        }
        main.child(list.child("A missing selected device blocks new playback for that source. Reconnect it or choose another output."))
    }
}
