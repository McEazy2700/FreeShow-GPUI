use super::*;
use crate::{Screen, overlays::Stack};
use std::{sync::Arc, time::Instant};

#[derive(Default, Clone)]
pub(crate) struct Bus(BTreeMap<usize, Arc<Take>>);

#[derive(Default, Clone, Copy)]
struct Layers {
    background: bool,
    slides: bool,
    overlays: bool,
    program: bool,
    live: bool,
}
pub(super) struct Take {
    pub key: String,
    pub name: String,
    layers: Layers,
    pub style: Option<Style>,
    stack: Stack,
}

fn imported_style(v: &V, layers: &mut Layers) -> Result<Style> {
    ensure!(v.is_object(), "Unknown output style. Choose a local style");
    if let Some(mask) = v["layers"].as_array() {
        let has = |name: &str| mask.iter().any(|x| x == name);
        layers.background = has("background");
        layers.slides = has("slide");
        layers.overlays = has("overlays");
    }
    let mut style = Style::default();
    let size = if v["aspectRatio"].is_object() {
        &v["aspectRatio"]
    } else {
        &v["resolution"]
    };
    if size["outputResolutionAsRatio"] == true {
        style.resolution = None;
    } else if let (Some(w), Some(h)) = (size["width"].as_u64(), size["height"].as_u64()) {
        let factor = if w < 320 || h < 180 {
            1920 / w.max(1)
        } else {
            1
        };
        style.resolution = Some([
            u16::try_from(w.saturating_mul(factor))?,
            u16::try_from(h.saturating_mul(factor))?,
        ]);
    }
    style.fit = match v["fit"].as_str() {
        Some("contain") => crate::styles::Fit::Contain,
        Some("stretch" | "fill") => crate::styles::Fit::Stretch,
        _ => Default::default(),
    };
    if let Some(hex) = v["background"]
        .as_str()
        .and_then(|c| c.strip_prefix('#'))
        .filter(|s| s.len() == 6)
    {
        style.bg = u32::from_str_radix(hex, 16).ok();
    }
    style.validate()?;
    Ok(style)
}
impl Draft {
    pub fn compile(&self, book: &Book) -> Result<Take> {
        self.scene.compile_with(&self.key, book, &self.cards)
    }
}
impl Scene {
    pub(super) fn compile_with(
        &self,
        key: &str,
        book: &Book,
        cards: &BTreeMap<String, Card>,
    ) -> Result<Take> {
        let c = &self.content;
        let mut layers = Layers::default();
        if !c.media.is_null() {
            ensure!(
                c.media["id"] == FEED,
                "Remap the external media input or choose None"
            );
            layers.live = true;
        }
        layers.program = !c.style.is_empty();
        layers.background = layers.program;
        layers.slides = layers.program;
        layers.overlays = layers.program;
        let style = match c.style.as_str() {
            "" | PROGRAM => None,
            "default" if !book.styles.contains_key("default") => None,
            SNAPSHOT => Some(
                c.gpui_style
                    .clone()
                    .context("Capture a local output style")?,
            ),
            key => Some(imported_style(
                book.styles.get(key).unwrap_or(&V::Null),
                &mut layers,
            )?),
        };
        let cards = c
            .overlays
            .iter()
            .filter(|k| !c.hidden_overlays.contains(k))
            .map(|key| {
                cards
                    .get(key)
                    .cloned()
                    .with_context(|| format!("Missing overlay • {key}"))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Take {
            key: key.to_owned(),
            name: self.label().into(),
            layers,
            style,
            stack: Stack::scene(&cards, Instant::now())?,
        })
    }
}
impl Take {
    pub fn ready(&self, desk: &Desk) -> Result<()> {
        ensure!(
            !self.layers.live
                || desk.live.on_air() && !desk.screen.hide_bg && desk.screen.motion.is_some(),
            "Take a camera or monitor live before switching to this scene"
        );
        Ok(())
    }
    fn motion(&self, on_air: bool) -> bool {
        self.layers.background || self.layers.live && on_air
    }
    pub fn compose(&self, d: &Desk) -> Screen {
        let l = self.layers;
        let mut out = if l.program {
            d.screen.clone()
        } else {
            Screen::default()
        };
        out.scenes = Default::default();
        if !l.slides {
            out.hide_text = true;
            out.item_visibility = None;
            // hide_text only suppresses text boxes. Suppress non-text slide
            // items as well, without losing the program's background.
            for c in [&mut out.current, &mut out.previous].into_iter().flatten() {
                Arc::make_mut(c).layers = Default::default();
            }
        }
        if !l.background || !l.slides {
            out.video_items = Default::default();
            out.old_video_items = Default::default();
        }
        if !l.background {
            out.motion = None;
            out.camera_item = None;
            out.hide_bg = true;
        }
        if l.live && d.live.on_air() && !d.screen.hide_bg {
            out.hide_bg = false;
            out.motion = d.screen.motion.clone();
        }
        if !l.overlays {
            out.clear_overlays(true);
        }
        if !self.stack.empty() {
            (out.overlay_layers, out.overlay) = self.stack.compose_scene(d, &out.overlay_layers);
        }
        out
    }
}
impl Bus {
    pub fn active(&self) -> bool {
        !self.0.is_empty()
    }
    pub fn contains(&self, key: &str) -> bool {
        self.0.values().any(|s| s.key == key)
    }
    pub(super) fn get(&self, i: usize) -> Option<&Take> {
        self.0.get(&i).map(Arc::as_ref)
    }
    pub(crate) fn overrides_style(&self, i: usize) -> bool {
        self.get(i).is_some_and(|s| s.style.is_some())
    }
    pub fn style(&self, i: usize, base: &Style) -> Style {
        self.get(i)
            .and_then(|s| s.style.as_ref())
            .unwrap_or(base)
            .clone()
    }
    pub(crate) fn slide_media(&self, i: usize) -> bool {
        self.get(i)
            .is_none_or(|s| s.layers.program && s.layers.background && s.layers.slides)
    }
    pub fn motion(&self, i: usize, on_air: bool) -> bool {
        self.get(i).is_none_or(|s| s.motion(on_air))
    }
    pub fn ticking(&self) -> bool {
        self.0
            .values()
            .any(|s| s.stack.ticking() || s.stack.moving())
    }
    pub fn remove_display(&mut self, i: usize) {
        let old = std::mem::take(&mut self.0);
        for (k, s) in old {
            if k != i {
                self.0.insert(if k > i { k - 1 } else { k }, s);
            }
        }
    }
    pub fn release(&mut self, i: Option<usize>) {
        if let Some(i) = i {
            self.0.remove(&i);
        } else {
            self.0.clear();
        }
    }
    pub(super) fn put(&mut self, scene: Take, targets: Vec<usize>) {
        let scene = Arc::new(scene);
        for target in targets {
            self.0.insert(target, scene.clone());
        }
    }
}
impl Desk {
    pub(crate) fn scene_program(&self, i: usize) -> Screen {
        if let Some(t) = self.screen.scenes.get(i) {
            t.compose(self)
        } else {
            self.screen.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_layers_and_aspect_ratio_are_applied_to_the_scene_only() {
        let mut mask = Layers::default();
        let style = imported_style(&json!({"layers":["background","overlays"],"aspectRatio":{"width":16,"height":9},"background":"#40fefa","fit":"contain"}), &mut mask).unwrap();
        assert!(mask.background && mask.overlays && !mask.slides);
        assert_eq!(style.resolution, Some([1920, 1080]));
        assert_eq!(style.bg, Some(0x40fefa));
        assert_eq!(style.fit, crate::styles::Fit::Contain);
        assert!(imported_style(&V::Null, &mut mask).is_err());
    }

    #[test]
    fn removing_output_does_not_transfer_a_scene_to_its_replacement() {
        let mut bus = Bus::default();
        let take = |key: &str| Take {
            key: key.into(),
            name: key.into(),
            layers: Layers::default(),
            style: None,
            stack: Default::default(),
        };
        bus.put(take("Title"), vec![0, 2]);
        bus.put(take("Intermission"), vec![3]);
        bus.remove_display(2);
        assert_eq!(bus.get(0).unwrap().key, "Title");
        assert_eq!(bus.get(2).unwrap().key, "Intermission");
        assert!(!bus.motion(2, true));
        assert!(bus.motion(1, true));
        assert!(bus.get(3).is_none());
        bus.release(Some(0));
        assert!(bus.get(2).is_some());
        bus.release(None);
        assert!(!bus.active());
    }
}
