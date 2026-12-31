use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    Stretch,
}
impl Fit {
    pub fn mode(self) -> gpui::ObjectFit {
        match self {
            Self::Cover => gpui::ObjectFit::Cover,
            Self::Contain => gpui::ObjectFit::Contain,
            Self::Stretch => gpui::ObjectFit::Fill,
        }
    }
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    Source,
    Center,
    Lower,
    Upper,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextBox {
    bounds: [i16; 4],
    family: Option<String>,
    fg: u32,
    size: u16,
    bold: bool,
    italic: bool,
    align: String,
    vertical: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    boxes: Vec<TextBox>,
}
fn simple(s: &str) -> bool {
    !s.is_empty() && s.len() <= 400 && !s.chars().any(char::is_control)
}
impl Template {
    // Snapshot visual text attributes only. Imported template actions, media
    // paths, notes and sample lyrics never become part of display preferences.
    pub fn read(doc: &crate::V) -> Result<Self> {
        let name = crate::string(&doc["name"]).to_owned();
        let boxes = doc["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| v["lines"].is_array())
            .map(|source| {
                let l = crate::Layer::read(0, source);
                TextBox {
                    bounds: l.bounds.map(|x| x.round() as i16),
                    family: l.family,
                    fg: l.fg,
                    size: l.size.round() as u16,
                    bold: l.bold,
                    italic: l.italic,
                    align: l.align,
                    vertical: l.vertical,
                }
            })
            .collect();
        let template = Self { name, boxes };
        template.validate()?;
        Ok(template)
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            simple(&self.name) && (1..=256).contains(&self.boxes.len()),
            "Use a template with text boxes"
        );
        for b in &self.boxes {
            let [x, y, w, h] = b.bounds;
            ensure!(
                (-1920..=3840).contains(&x)
                    && (-1080..=2160).contains(&y)
                    && (1..=3840).contains(&w)
                    && (1..=2160).contains(&h)
                    && (12..=400).contains(&b.size)
                    && b.fg <= 0xffffff
                    && b.family.as_deref().is_none_or(simple)
                    && simple(&b.align)
                    && simple(&b.vertical),
                "Invalid text template"
            );
        }
        Ok(())
    }
    pub fn apply(&self, l: &mut crate::Layer, index: usize) {
        let b = &self.boxes[index.min(self.boxes.len() - 1)];
        if index < self.boxes.len() {
            l.bounds = b.bounds.map(f32::from);
        }
        l.family = b.family.clone();
        l.fg = b.fg;
        l.size = b.size as f32;
        l.bold = b.bold;
        l.italic = b.italic;
        l.align = b.align.clone();
        l.vertical = b.vertical.clone();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub resolution: Option<[u16; 2]>,
    /// Physical output margins in logical pixels, top/right/bottom/left.
    pub crop: [u16; 4],
    pub fit: Fit,
    pub layout: Layout,
    pub scale: u16,
    pub family: Option<String>,
    pub fg: Option<u32>,
    pub bg: Option<u32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub band: Option<u32>,
    pub template: Option<Arc<Template>>,
    pub scripture: Option<Arc<Template>>,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            resolution: Some([1920, 1080]),
            crop: [0; 4],
            fit: Fit::Cover,
            layout: Layout::Source,
            scale: 100,
            family: None,
            fg: None,
            bg: None,
            band: None,
            bold: None,
            italic: None,
            template: None,
            scripture: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preset {
    Original,
    Captions,
    Contrast,
    Key,
    Vertical,
    Classic,
}
impl Preset {
    pub fn style(self) -> Style {
        let bright = Style {
            fg: Some(0xffffff),
            bold: Some(true),
            ..Default::default()
        };
        let lower = Style {
            layout: Layout::Lower,
            band: Some(0x070914),
            scale: 80,
            ..bright.clone()
        };
        match self {
            Self::Original => Style::default(),
            Self::Captions => lower,
            Self::Contrast => Style {
                layout: Layout::Center,
                scale: 130,
                bg: Some(0),
                ..bright
            },
            Self::Key => Style {
                bg: Some(0x00ff00),
                band: None,
                ..lower
            },
            Self::Vertical => Style {
                resolution: Some([1080, 1920]),
                layout: Layout::Center,
                scale: 130,
                ..bright
            },
            Self::Classic => Style {
                resolution: Some([1024, 768]),
                fit: Fit::Contain,
                ..Default::default()
            },
        }
    }
}

impl Style {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.family.as_deref().is_none_or(simple),
            "Invalid font name"
        );
        if let Some([w, h]) = self.resolution {
            ensure!(
                (180..=8192).contains(&w)
                    && (180..=8192).contains(&h)
                    && w as u32 <= 8 * h as u32
                    && h as u32 <= 8 * w as u32,
                "Enter a resolution from 180 to 8192 pixels with an aspect ratio between 1∶8 and 8∶1"
            );
        }
        ensure!(
            self.crop.iter().all(|&n| n <= 8192),
            "Margins cannot exceed 8192 pixels"
        );
        ensure!(
            (25..=300).contains(&self.scale),
            "Use a text scale from 25% to 300%"
        );
        ensure!(
            [self.fg, self.bg, self.band]
                .into_iter()
                .flatten()
                .all(|c| c <= 0xffffff),
            "Invalid style color"
        );
        for t in [&self.template, &self.scripture].into_iter().flatten() {
            t.validate()?;
        }
        Ok(())
    }
    pub fn bounds(&self, [width, height]: [f32; 2]) -> Option<Viewport> {
        let [top, right, bottom, left] = self.crop.map(f32::from);
        let available = [width - right - left, height - top - bottom];
        if !available.iter().all(|v| v.is_finite() && *v >= 1.) {
            return None;
        }
        let [rw, rh] = self
            .resolution
            .map(|[a, b]| [f32::from(a), f32::from(b)])
            .unwrap_or(available);
        let ratio = (rh / rw).clamp(0.125, 8.);
        let w = available[0].min(available[1] / ratio);
        let h = w * ratio;
        Some(Viewport {
            left: left + (available[0] - w) * 0.5,
            top: top + (available[1] - h) * 0.5,
            width: w,
            canvas: Canvas {
                ratio,
                fit: self.fit,
                bg: self.bg,
            },
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvas {
    pub ratio: f32,
    pub fit: Fit,
    pub bg: Option<u32>,
}
impl Default for Canvas {
    fn default() -> Self {
        Self {
            ratio: 9. / 16.,
            fit: Fit::Cover,
            bg: None,
        }
    }
}
impl Canvas {
    pub fn height(self, w: f32) -> f32 {
        w * self.ratio
    }
    pub fn y_factor(self) -> f32 {
        self.ratio * (16. / 9.)
    }
}
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Viewport {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub canvas: Canvas,
}
