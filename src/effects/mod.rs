//! Built-in FreeShow effects. Each output shares a time origin and immutable
//! layers. The operator can audition settings without touching live output.
use super::*;
use anyhow::Context as _;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
mod render;

#[derive(Clone, Copy, Debug)]
enum Kind {
    Stars,
    Wave,
    Spot,
    Rain,
    Snow,
    Fireworks,
    Mesh,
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
}
fn color_value(value: &str) -> (u32, f32) {
    if value.starts_with("rgb") {
        let nums: Vec<f32> = value
            .split(['(', ',', '/', ' ', ')'])
            .filter_map(|v| v.parse().ok())
            .collect();
        if nums.len() >= 3 {
            return (
                (nums[0] as u8 as u32) << 16 | (nums[1] as u8 as u32) << 8 | nums[2] as u8 as u32,
                nums.get(3).copied().unwrap_or(1.).clamp(0., 1.),
            );
        }
    }
    (color(value, 0xffffff), 1.)
}
impl LayerSpec {
    fn read(v: &V) -> Result<Self> {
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
            other => anyhow::bail!("Unknown layer {other}"),
        };
        let (color, alpha) = color_value(string(&v["color"]));
        let palette: Vec<_> = v["colors"]
            .as_array()
            .into_iter()
            .flatten()
            .take(64)
            .map(|c| color_value(string(c)).0)
            .collect();
        ensure!(
            !matches!(kind, Kind::Mesh) || palette.len() > 1,
            "Missing gradient colors"
        );
        Ok(Self {
            kind,
            size: size.clamp(0.1, 200.),
            span: span.clamp(0., 3000.),
            count: n("count", 100.).clamp(1., 1500.) as u32,
            speed: n("speed", n("swaySpeed", 1.)).clamp(-20., 20.),
            x: n("x", 0.5),
            y: n("offset", 0.15),
            color,
            alpha,
            palette,
        })
    }
}
struct Spec {
    id: String,
    name: String,
    layers: Vec<LayerSpec>,
    bg: Option<(u32, u32)>,
    defaults: Params,
}
impl Spec {
    fn parse(value: &V) -> Result<Self> {
        let layers = value["items"]
            .as_array()
            .context("Missing layers")?
            .iter()
            .map(LayerSpec::read)
            .collect::<Result<Vec<_>>>()?;
        let bg = string(&value["background"]);
        let bg = if bg.starts_with("linear-gradient(") {
            bg[16..]
                .trim_end_matches(')')
                .split_once(',')
                .map(|(a, b)| (color(a.trim(), 0), color(b.trim(), 0)))
        } else if bg.is_empty() {
            None
        } else {
            let c = color(bg, 0);
            Some((c, c))
        };
        Ok(Self {
            id: string(&value["id"]).to_owned(),
            name: string(&value["name"]).to_owned(),
            layers,
            bg,
            defaults: Params {
                speed: 1.,
                alpha: 1.,
                under: value["placeUnderSlide"] == true,
                seconds: 0,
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
        (0.1..=4.).contains(&self.speed)
            && (0.05..=1.).contains(&self.alpha)
            && self.seconds <= 3600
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
    pub(crate) fn draw(&self, base: Div, under: bool) -> Div {
        if self.params.under != under {
            return base;
        }
        base.child(render::paint(self.clone()))
    }
}
pub(super) struct Panel {
    specs: Vec<Arc<Spec>>,
    custom: BTreeMap<String, Params>,
    audition: Option<Running>,
    error: Option<String>,
}
fn path() -> PathBuf {
    home().join("effects.json")
}
impl Default for Panel {
    fn default() -> Self {
        let specs = serde_json::from_str::<Vec<V>>(include_str!("presets.json"))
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
        Self {
            specs,
            custom,
            audition: None,
            error,
        }
    }
}
#[derive(Clone, Debug)]
pub(super) enum Action {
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
        let params = p.custom.get(key).copied().unwrap_or(spec.defaults);
        self.screen.effect = Some(Running {
            spec,
            params,
            since: Instant::now(),
        });
        Ok(())
    }
    pub(super) fn effect_action(&mut self, a: Action) -> Result<()> {
        use self::Action::{Clear, Duration, Layer, Opacity, Reset, Save, Select, Speed, Take};
        let p = &mut self.effects;
        match a {
            Select(i) => {
                let spec = p.specs.get(i).context("Choose an effect")?.clone();
                let params = p.custom.get(&spec.id).copied().unwrap_or(spec.defaults);
                p.audition = Some(Running {
                    spec,
                    params,
                    since: Instant::now(),
                });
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
            Select(_) | Clear => unreachable!(),
        }
        Ok(())
    }
    pub(super) fn effects_tray(&self, cx: &Context<Self>) -> (Div, Div) {
        use self::Action::{Clear, Duration, Layer, Opacity, Reset, Save, Select, Speed, Take};
        let button = |text: &str, a| ui::button(cx, "", text.to_owned(), Effect(a)).px_1();
        let mut header = row()
            .gap_2()
            .child(ui::button(cx, "stop", "Stop effect", Effect(Clear)));
        let mut body = row().w_full().items_start().gap_2();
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
        (header, body)
    }
    pub(super) fn animate_effect_preview(&self, w: &Window) {
        if self.drawer == "Effects" && self.effects.audition.is_some() {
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
            }
            _ => unreachable!(),
        }
    }
}
