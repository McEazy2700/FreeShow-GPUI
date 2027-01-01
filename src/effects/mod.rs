//! Built-in FreeShow effects. Each output shares a time origin and immutable
//! layers. The operator can audition settings without touching live output.
use super::*;
use anyhow::Context as _;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
mod catalog;
mod designer;
mod library;
mod render;
pub(super) use designer::Edit;

#[derive(Clone, Copy, Debug)]
enum Kind {
    Stars,
    Wave,
    Spot,
    Rain,
    Snow,
    Fireworks,
    Mesh,
    Procedural,
}
struct LayerSpec {
    kind: Kind,
    count: u32,
    size: f32,
    speed: f32,
    x: f32,
    y: f32,
    span: f32,
    color: u32,
    alpha: f32,
    palette: Vec<u32>,
    item: V,
    aux: u32,
    stops: Vec<(f32, (u32, f32))>,
    mesh_rect: Option<[f32; 4]>,
}
fn color_value(value: &str) -> (u32, f32) {
    catalog::parse_color(value).unwrap_or((0xffffff, 1.))
}
impl LayerSpec {
    fn f(&self, key: &str) -> f32 {
        self.item[key].as_f64().unwrap_or(0.).clamp(-10000., 10000.) as f32
    }
    fn read(v: &V) -> Result<Self> {
        let item = catalog::layer(v)?;
        let v = &item;
        let n = |k: &str, d: f32| v[k].as_f64().map(|a| a as f32).unwrap_or(d);
        let (kind, size, span) = match string(&v["type"]) {
            "stars" => (Kind::Stars, n("size", 1.), 0.),
            "wave" => (
                Kind::Wave,
                n("amplitude", 10.),
                n("wavelength", 200.).max(50.),
            ),
            "spotlight" => (Kind::Spot, n("swayAmplitude", 1.), n("baseWidth", 1000.)),
            "rain" => (Kind::Rain, n("width", 1.), n("length", 10.)),
            "snow" => (Kind::Snow, n("size", 2.), n("drift", 2.)),
            "fireworks" => (Kind::Fireworks, n("size", 1.5), 0.),
            "mesh_gradient" => (Kind::Mesh, 0., 0.),
            _ => (Kind::Procedural, n("size", 1.), 0.),
        };
        let rays = v["type"] == "rays";
        let (color, alpha) = color_value(string(&v[if rays { "color_1" } else { "color" }]));
        let aux = color_value(string(&v[if rays { "color_2" } else { "windowColor" }])).0;
        let palette: Vec<_> = v[if v["type"] == "aurora" {
            "colorStops"
        } else {
            "colors"
        }]
        .as_array()
        .into_iter()
        .flatten()
        .take(64)
        .map(|c| color_value(string(c)).0)
        .collect();
        let stops = if v["type"] != "cycle" {
            Vec::new()
        } else if let Some(values) = v["phases"].as_array() {
            values
                .iter()
                .map(|p| {
                    (
                        p["stop"].as_f64().unwrap() as f32,
                        color_value(string(&p["color"])),
                    )
                })
                .collect()
        } else {
            let colors = v["colors"].as_array().context("Invalid cycle colors")?;
            colors
                .iter()
                .enumerate()
                .map(|(i, c)| (i as f32 / colors.len() as f32, color_value(string(c))))
                .chain([(1., color_value(string(&colors[0])))])
                .collect()
        };
        ensure!(
            !matches!(kind, Kind::Mesh) || palette.len() > 1,
            "Missing gradient colors"
        );
        Ok(Self {
            kind,
            size: size.clamp(0., 500.),
            span: span.clamp(0., 10000.),
            count: n("count", 100.).clamp(1., 1500.) as u32,
            speed: n("speed", n("swaySpeed", n("rotationSpeed", 1.))).clamp(-100., 100.),
            x: n("x", 0.5),
            y: n("offset", 0.15),
            color,
            alpha,
            palette,
            mesh_rect: catalog::mesh_rect(&item)?,
            item,
            aux,
            stops,
        })
    }
}
struct Spec {
    id: String,
    name: String,
    layers: Vec<LayerSpec>,
    bg: Option<(u32, u32)>,
    defaults: Params,
    raw: V,
}
impl Spec {
    fn parse(value: &V) -> Result<Self> {
        let items = value["items"].as_array().context("Missing layers")?;
        ensure!(
            items.len() <= catalog::MAX_LAYERS,
            "Use at most 24 effect layers"
        );
        let mut layers = vec![];
        let mut work = 0;
        for item in items {
            let layer = LayerSpec::read(item)?;
            work += catalog::work(&layer);
            ensure!(
                work <= 8000,
                "Reduce particle counts or layers before saving"
            );
            if item["hidden"] != true {
                layers.push(layer);
            }
        }
        let bg = catalog::background(string(&value["background"]))?;
        Ok(Self {
            id: string(&value["id"]).to_owned(),
            name: string(&value["name"]).to_owned(),
            layers,
            bg,
            raw: value.clone(),
            defaults: Params {
                speed: value["gpuiSpeed"].as_f64().unwrap_or(1.) as f32,
                alpha: value["opacity"].as_f64().unwrap_or(1.) as f32,
                under: value["placeUnderSlide"] == true,
                seconds: value["displayDuration"].as_u64().unwrap_or(0) as u32,
            },
        })
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
struct Params {
    speed: f32,
    alpha: f32,
    under: bool,
    seconds: u32,
}
impl Params {
    fn valid(&self) -> bool {
        (0.1..=4.).contains(&self.speed) && (0.0..=1.).contains(&self.alpha) && self.seconds <= 3600
    }
}
#[derive(Clone)]
pub(crate) struct Running {
    spec: Arc<Spec>,
    params: Params,
    since: Instant,
}
impl Running {
    pub(super) fn expired(&self, now: Instant) -> bool {
        self.params.seconds != 0
            && now.saturating_duration_since(self.since).as_secs() >= u64::from(self.params.seconds)
    }
    /// Expiry is checked by Screen::pulse even while every layer is still.
    pub(crate) fn animating(&self) -> bool {
        if self.params.alpha == 0. {
            return false;
        }
        self.spec
            .layers
            .iter()
            .any(|l| match string(&l.item["type"]) {
                "rainbow" | "mountains" => false,
                "city" => l.item["night"] == true && l.f("flickerSpeed") != 0.,
                "lens_flare" => true,
                "bubbles" => l.speed != 0. || l.f("pulseSpeed") != 0.,
                "candle" => l.item["lit"] == true && l.speed != 0.,
                "mesh_gradient" => l.f("motion") != 0. && l.speed != 0.,
                "spotlight" => l.size != 0. && l.speed != 0.,
                "confetti" => {
                    l.speed != 0.
                        && (l.item["loop"] == true
                            || self.since.elapsed().as_secs_f32()
                                * self.params.speed
                                * l.speed.abs()
                                < 5.)
                }
                _ => l.speed != 0.,
            })
    }
    pub(crate) fn draw(&self, base: Div, under: bool) -> Div {
        if self.params.under != under {
            return base;
        }
        base.child(render::paint(self.clone()))
    }
}
pub(super) struct Panel {
    specs: Vec<Arc<Spec>>,
    builtin: usize,
    library: catalog::Book,
    library_error: Option<String>,
    draft: Option<designer::Draft>,
    confirming: Option<String>,
    pending: Option<catalog::Pending>,
    custom: BTreeMap<String, Params>,
    audition: Option<Running>,
    error: Option<String>,
}
fn path() -> PathBuf {
    home().join("effects.json")
}
impl Default for Panel {
    fn default() -> Self {
        let specs: Vec<_> = serde_json::from_str::<Vec<V>>(include_str!("presets.json"))
            .expect("effect data")
            .iter()
            .map(|v| Arc::new(Spec::parse(v).expect("built-in effect")))
            .collect();
        let read = || -> Result<BTreeMap<String, Params>> {
            if !path().try_exists()? {
                return Ok(BTreeMap::new());
            }
            ensure!(path().metadata()?.len() < 65536, "Settings file too large");
            let saved: BTreeMap<String, Params> = serde_json::from_slice(&std::fs::read(path())?)?;
            ensure!(
                saved.values().all(Params::valid),
                "Invalid effect preferences"
            );
            Ok(saved)
        };
        let (custom, error) = match read() {
            Ok(s) => (s, None),
            Err(e) => (BTreeMap::new(), Some(e.to_string())),
        };
        let mut panel = Self {
            builtin: specs.len(),
            specs,
            library: Default::default(),
            library_error: None,
            confirming: None,
            pending: None,
            draft: None,
            custom,
            audition: None,
            error,
        };
        if let Err(e) = panel.load_custom() {
            panel.library_error = Some(e.to_string());
        }
        panel
    }
}
#[derive(Clone, Debug)]
pub(super) enum Action {
    Edit(Edit),
    Select(usize),
    Take,
    Clear,
    Speed(f32),
    Opacity(f32),
    Layer,
    Duration,
    Save,
    Reset,
}
impl Desk {
    pub(crate) fn api_effect(&mut self, key: &str) -> Result<()> {
        ensure!(!self.locked, "Unlock output first");
        let p = &self.effects;
        let spec = p
            .specs
            .iter()
            .find(|s| s.id == key)
            .context("Unknown effect preset")?
            .clone();
        let params = if p.library.contains_key(key) {
            spec.defaults
        } else {
            p.custom.get(key).copied().unwrap_or(spec.defaults)
        };
        self.screen.effect = Some(Running {
            spec,
            params,
            since: Instant::now(),
        });
        Ok(())
    }
    pub(super) fn effect_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use self::Action::{Clear, Duration, Layer, Opacity, Reset, Save, Select, Speed, Take};
        if let Action::Edit(edit) = a {
            return self.edit_effect(edit, w, cx);
        }
        let p = &mut self.effects;
        p.confirming = None;
        ensure!(
            p.draft.is_none() || matches!(a, Clear),
            "Finish the current effect first"
        );
        match a {
            Select(i) => return p.select(i),
            Save if p
                .audition
                .as_ref()
                .is_some_and(|a| p.library.contains_key(&a.spec.id)) =>
            {
                let draft = p.audition.as_ref().unwrap();
                let key = draft.spec.id.clone();
                let mut book = p.library.clone();
                book.insert(key.clone(), draft.document());
                p.replace(book)?;
                p.select_key(&key)?;
                self.status = "Effect settings saved".into();
                return Ok(());
            }
            Clear => {
                ensure!(!self.locked, "Unlock output first");
                self.screen.effect = None;
                return Ok(());
            }
            _ => {}
        }
        let draft = p.audition.as_mut().context("Select a preset first")?;
        let params = &mut draft.params;
        match a {
            Take => {
                ensure!(!self.locked, "Unlock output first");
                self.screen.effect = Some(Running {
                    since: Instant::now(),
                    ..draft.clone()
                });
            }
            Layer => params.under = !params.under,
            Speed(delta) => params.speed = (params.speed + delta).clamp(0.1, 4.),
            Opacity(delta) => params.alpha = (params.alpha + delta).clamp(0.05, 1.),
            Duration => {
                params.seconds = match params.seconds {
                    0 => 4,
                    4 => 10,
                    10 => 30,
                    30 => 60,
                    _ => 0,
                }
            }
            Save => {
                if let Some(e) = &p.error {
                    anyhow::bail!("Review damaged effects.json before saving: {e}");
                }
                let mut tmp = p.custom.clone();
                tmp.insert(draft.spec.id.clone(), *params);
                save_json(&path(), &tmp)?;
                p.custom = tmp;
                self.status = "Effect settings saved".into();
            }
            Reset => *params = draft.spec.defaults,
            Select(_) | Clear | Action::Edit(_) => unreachable!(),
        }
        Ok(())
    }
    pub(super) fn effects_tray(&self, cx: &Context<Self>) -> (Div, Div) {
        use self::Action::{Clear, Duration, Layer, Opacity, Reset, Save, Select, Speed, Take};
        if let Some(pending) = &self.effects.pending {
            let head = row()
                .gap_2()
                .child(ui::button(cx, "stop", "Stop effect", Effect(Clear)))
                .child(ui::button(
                    cx,
                    "",
                    "Cancel",
                    Effect(Action::Edit(Edit::Cancel)),
                ))
                .child(format!(
                    "Choose an effect to review • {} compatible • {} skipped",
                    pending.items.len(),
                    pending.skipped
                ));
            let body = row().w_full().flex_none().gap_1().flex_wrap().children(
                pending.items.iter().enumerate().map(|(i, item)| {
                    ui::button(
                        cx,
                        "",
                        string(&item["name"]).to_owned(),
                        Effect(Action::Edit(Edit::Pick(i))),
                    )
                }),
            );
            return (head, body);
        }
        if let Some(draft) = &self.effects.draft {
            return draft.panel(cx);
        }
        let button = |text: &str, a| ui::button(cx, "", text.to_owned(), Effect(a)).px_1();
        let mut header = row()
            .id("effect-tools")
            .overflow_x_scroll()
            .w_full()
            .gap_1()
            .child(ui::button(cx, "stop", "Stop effect", Effect(Clear)))
            .child(button("New", Action::Edit(Edit::New)))
            .child(button("Import", Action::Edit(Edit::Import)));
        let mut body = row().w_full().items_start().flex_none().gap_2();
        if let Some(d) = &self.effects.audition {
            let p = &d.params;
            header = header
                .child(button("Take live", Take).bg(theme::chrome(0x9c2542)))
                .child(button(
                    if p.under { "Under slide" } else { "Over slide" },
                    Layer,
                ))
                .child(button("−", Speed(-0.1)))
                .child(format!("{:.1}×", p.speed))
                .child(button("+", Speed(0.1)))
                .child(button("−", Opacity(-0.05)))
                .child(format!("{:.0}%", p.alpha * 100.))
                .child(button("+", Opacity(0.05)))
                .child(button(
                    &if p.seconds == 0 {
                        "Continuous".into()
                    } else {
                        format!("{} s", p.seconds)
                    },
                    Duration,
                ))
                .child(button("Save", Save))
                .child(button("Reset", Reset));
            let custom = self.effects.library.contains_key(&d.spec.id);
            header = header
                .when(custom, |v| {
                    v.child(button("Edit", Action::Edit(Edit::Open(false))))
                })
                .child(button("Copy", Action::Edit(Edit::Open(true))))
                .child(button("Export", Action::Edit(Edit::Export)))
                .when(custom, |v| {
                    v.child(button(
                        if self.effects.confirming.as_ref() == Some(&d.spec.id) {
                            "Confirm delete"
                        } else {
                            "Delete"
                        },
                        Action::Edit(Edit::Delete),
                    ))
                });
            body = body.child(
                div()
                    .relative()
                    .overflow_hidden()
                    .w(px(176.))
                    .h(px(99.))
                    .flex_none()
                    .bg(rgb(0x0c0c18))
                    .child(render::paint(d.clone())),
            );
        } else {
            header = header.child("Select a preset to preview privately.");
        }
        if let Some(live) = &self.screen.effect {
            header = header.child(format!("Live • {}", live.spec.name));
        }
        body = body.child(row().flex_1().min_w_0().gap_1().flex_wrap().children(
            self.effects.specs.iter().enumerate().map(|(i, e)| {
                let selected = self
                    .effects
                    .audition
                    .as_ref()
                    .is_some_and(|d| d.spec.id == e.id);
                button(&e.name, Select(i))
                    .px_2()
                    .bg(theme::chrome(if selected { 0x8d2560 } else { 0x191923 }))
            }),
        ));
        let mut panel = col().flex_none().gap_1().child(body);
        if let Some(e) = &self.effects.library_error {
            panel = panel.child(format!("Review custom-effects.json • {e}"));
        }
        if let Some(d) = &self.effects.audition
            && self.effects.library.contains_key(&d.spec.id)
        {
            panel = panel.child(format!("{} • ID {}", d.spec.name, d.spec.id));
        }
        (row().w_full().child(header), panel)
    }
    pub(super) fn animate_effect_preview(&self, w: &Window) {
        if self.drawer == "Effects"
            && self.effects.pending.is_none()
            && self
                .effects
                .draft
                .as_ref()
                .map(|d| &d.sample)
                .or(self.effects.audition.as_ref())
                .is_some_and(Running::animating)
        {
            w.request_animation_frame();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::{Kind, Params, Running, Spec, color_value};
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    #[test]
    fn all_default_palette_and_particle_descriptions_are_valid() {
        let docs: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("presets.json")).unwrap();
        assert_eq!(docs.len(), 23);
        for v in docs {
            let s = Spec::parse(&v).unwrap();
            assert!(s.defaults.valid() && !s.name.is_empty() && !s.id.is_empty());
            if s.id == "ocean" {
                assert_eq!(s.bg, Some((0x003366, 0x001d3d)));
                assert_eq!(s.layers.len(), 6);
            }
            for l in s.layers {
                if matches!(l.kind, Kind::Mesh) {
                    assert!(l.palette.len() >= 16);
                }
            }
        }
        assert_eq!(color_value("rgb(255 255 255 / 0.15)"), (0xffffff, 0.15));
        assert_eq!(color_value("rgba(10, 40, 90, 0.6)"), (0x0a285a, 0.6));
    }
    #[test]
    fn only_timed_effects_expire_and_settings_are_bounded() {
        let d: Vec<serde_json::Value> = serde_json::from_str(include_str!("presets.json")).unwrap();
        let spec = Arc::new(Spec::parse(&d[0]).unwrap());
        let mut e = Running {
            params: spec.defaults,
            spec,
            since: Instant::now(),
        };
        assert!(!e.expired(e.since + Duration::from_secs(5000)));
        e.params.seconds = 4;
        assert!(!e.expired(e.since + Duration::from_millis(3999)));
        assert!(e.expired(e.since + Duration::from_secs(4)));
        assert!(
            !Params {
                speed: f32::NAN,
                ..e.params
            }
            .valid()
        );
        assert!(
            !Params {
                alpha: 2.,
                ..e.params
            }
            .valid()
        );
    }
}

#[cfg(test)]
impl Desk {
    pub(super) fn exercise_effects(&mut self, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        let select = |idx| Cmd::Effect(Action::Select(idx));
        let take = Cmd::Effect(Action::Take);
        let clear = Cmd::Effect(Action::Clear);
        if self.effects.draft.is_some() {
            self.handle(Cmd::Effect(Action::Edit(Edit::Cancel)), w, cx);
        }
        match n {
            0 => {
                self.handle(Page("Show"), w, cx);
                self.handle(Drawer("Effects"), w, cx);
                assert!(!self.locked);
                self.handle(select(0), w, cx);
                assert!(self.screen.effect.is_none());
                self.handle(Lock, w, cx);
                self.handle(take, w, cx);
                assert!(self.screen.effect.is_none());
                self.handle(Lock, w, cx);
            }
            1..=23 => {
                self.handle(select(n - 1), w, cx);
                let name = self.effects.specs[n - 1].id.clone();
                self.handle(take, w, cx);
                assert_eq!(self.screen.effect.as_ref().unwrap().spec.id, name);
                let other = self.effects.specs[n % 23].id.clone();
                self.api_request(&json!({"action":"id_start_effect","id":other}), w, cx)
                    .unwrap();
                assert_eq!(self.screen.effect.as_ref().unwrap().spec.id, other);
                assert_eq!(self.effects.audition.as_ref().unwrap().spec.id, name);
                self.handle(Cmd::Effect(Action::Take), w, cx);
                let kind = catalog::ITEMS
                    .keys()
                    .filter(|k| !matches!(k.as_str(), "stars" | "wave"))
                    .nth(n - 1)
                    .unwrap()
                    .clone();
                self.edit_effect(Edit::New, w, cx).unwrap();
                self.edit_effect(Edit::Add(kind), w, cx).unwrap();
                assert_eq!(self.screen.effect.as_ref().unwrap().spec.id, name);
            }
            24 => {
                self.handle(Cmd::Effect(Action::Opacity(-0.5)), w, cx);
                self.handle(Cmd::Effect(Action::Speed(0.5)), w, cx);
                self.handle(Cmd::Effect(Action::Layer), w, cx);
                self.handle(Cmd::Effect(Action::Duration), w, cx);
                self.handle(Cmd::Effect(Action::Save), w, cx);
                let saved = self.effects.audition.as_ref().unwrap();
                assert_eq!(Panel::default().custom[&saved.spec.id], saved.params);
                assert_eq!(self.screen.effect.as_ref().unwrap().params.alpha, 1.);
                self.handle(take, w, cx);
                assert_eq!(self.screen.effect.as_ref().unwrap().params.alpha, 0.5);
                self.handle(Lock, w, cx);
                self.handle(clear.clone(), w, cx);
                assert!(self.screen.effect.is_some());
                self.handle(Lock, w, cx);
            }
            25 => {
                self.handle(clear, w, cx);
                assert!(self.screen.effect.is_none());
                self.handle(take, w, cx);
                self.handle(Clear("All"), w, cx);
                assert!(self.screen.effect.is_none());
                self.exercise_effect_editor(w, cx);
            }
            _ => unreachable!(),
        }
    }
}
