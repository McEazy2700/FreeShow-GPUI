//! FreeShow .show documents. Keep the source JSON so edits retain unknown fields.
//! Flatten the active layout only when it changes, never in the paint loop.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

pub fn id() -> String {
    Uuid::new_v4().simple().to_string()
}
fn array(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn string(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
pub(crate) fn css<'a>(style: &'a str, key: &str) -> Option<&'a str> {
    style
        .split(';')
        .filter_map(|s| s.split_once(':'))
        .find_map(|(k, v)| (k.trim() == key).then_some(v.trim()))
}
pub fn color(s: &str, default: u32) -> u32 {
    s.strip_prefix('#')
        .filter(|s| s.len() == 6)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .unwrap_or(default)
}
pub const GROUPS: [(&str, u32); 8] = [
    ("Intro", 0xb56dff),
    ("Verse", 0x9461ff),
    ("Pre Chorus", 0xc23cff),
    ("Chorus", 0xff26d6),
    ("Bridge", 0xff3989),
    ("Tag", 0x8c5bff),
    ("Outro", 0xd757ff),
    ("Break", 0xff4c5d),
];
pub fn group_color(group: &str) -> u32 {
    GROUPS
        .iter()
        .find(|(g, _)| {
            group
                .get(..g.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(g))
        })
        .map_or(0xf0008c, |g| g.1)
}
#[derive(Clone, Debug)]
pub struct Layer {
    pub(crate) rotation: Option<crate::rotation::Rotation>,
    pub(crate) button: Option<Arc<crate::macros::output::Binding>>,
    pub scrolling: Option<crate::animation::Marquee>,
    pub timing: Option<Arc<crate::timing::Timing>>,
    pub chords: Option<Arc<crate::chords::Sheet>>,
    pub widget: Option<Arc<crate::widget::Widget>>,
    pub editable: bool,
    pub panel: Option<Arc<crate::decoration::Panel>>,
    pub fit: crate::decoration::Fit,
    pub(crate) crop: Option<Arc<crate::crop::Crop>>,
    pub camera: Option<Arc<crate::camera_item::Plate>>,
    pub(crate) video: Option<Arc<crate::video_item::Source>>,
    pub adjustment: Option<Arc<crate::filters::Plan>>,
    pub click_reveal: bool,
    pub line_reveal: bool,
    pub rich: crate::rich::Rich,
    pub item: usize,
    pub text: String,
    pub fg: u32,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub align: String,
    pub vertical: String,
    pub bounds: [f32; 4],
    pub family: Option<String>,
    pub image: Option<PathBuf>,
}
// Ignore network shares embedded in imported documents. Reading those paths
// can initiate Windows network authentication while drawing a thumbnail.
pub fn local_file(path: &Path) -> bool {
    let path = path.to_string_lossy();
    !path.starts_with(['\\', '/']) || !path[1..].starts_with(['\\', '/'])
}
impl Layer {
    pub(crate) fn read(item: usize, source: &V) -> Self {
        let binding = crate::variables::linked_item(source);
        let source = binding.as_ref().unwrap_or(source);
        let input = crate::camera_item::input(source);
        let video = crate::video_item::Source::read(source);
        let box_style = string(&source["style"]);
        let first = &source["lines"][0];
        let style = string(&first["text"][0]["style"]);
        let align = string(&source["align"]);
        let attr = |key: &str| css(style, key).or_else(|| css(box_style, key));
        let num = |s: &str| {
            s.trim_end_matches("px")
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
        };
        let bound = |key: &str, default: f32, axis: f32| {
            css(box_style, key)
                .and_then(|v| {
                    if let Some(p) = v.strip_suffix('%') {
                        num(p).map(|x| x * axis / 100.)
                    } else {
                        num(v)
                    }
                })
                .unwrap_or(default)
                .clamp(-axis, 2. * axis)
        };
        let bounds = [
            bound("left", 50., 1920.),
            bound("top", 88., 1080.),
            bound("width", 1820., 1920.).max(1.),
            bound("height", 904., 1080.).max(1.),
        ];
        let mut layer = Self {
            rotation: None,
            button: if input {
                None
            } else {
                crate::macros::output::Binding::read(&source["button"])
            },
            scrolling: crate::animation::Marquee::read(&source["scrolling"]),
            timing: source["actions"]
                .is_object()
                .then(|| Arc::new(crate::timing::Timing::read(&source["actions"]))),
            chords: if input {
                None
            } else {
                crate::chords::Sheet::read(source)
            },
            widget: crate::widget::Widget::read(source),
            camera: crate::camera_item::Plate::read(source),
            adjustment: if !input && source["src"].is_string() {
                crate::filters::Plan::media(source)
            } else {
                None
            },
            editable: video.is_none()
                && !input
                && source["lines"].is_array()
                && !matches!(
                    string(&source["type"]),
                    "icon"
                        | "visualizer"
                        | "captions"
                        | "clock"
                        | "qr_code"
                        | "table"
                        | "chart"
                        | "timer"
                        | "slide_tracker"
                        | "metronome"
                        | "weather"
                        | "events"
                ),
            video,
            panel: crate::decoration::Panel::read(box_style, bounds),
            fit: crate::decoration::Fit::read(source),
            crop: crate::crop::Crop::read(source),
            click_reveal: source["clickReveal"] == true,
            line_reveal: source["lineReveal"] == true,
            rich: Default::default(),
            item,
            text: if input {
                String::new()
            } else {
                text_of(source)
            },
            fg: color(attr("color").unwrap_or(""), 0xffffff),
            size: attr("font-size")
                .and_then(num)
                .unwrap_or(92.)
                .clamp(12., 400.),
            bold: matches!(attr("font-weight"), Some("bold" | "700" | "800" | "900")),
            italic: attr("font-style") == Some("italic"),
            align: css(string(&first["align"]), "text-align")
                .or_else(|| css(align, "text-align"))
                .unwrap_or("center")
                .into(),
            vertical: css(align, "align-items").unwrap_or("center").into(),
            bounds,
            family: attr("font-family")
                .and_then(|v| v.split(',').next())
                .map(|f| f.trim_matches([' ', '\'', '"']).to_owned()),
            image: source["src"]
                .as_str()
                .filter(|_| !input)
                .map(PathBuf::from)
                .filter(|p| {
                    local_file(p)
                        && matches!(ext(p).as_str(), "png" | "jpeg" | "jpg" | "gif" | "webp")
                }),
        };
        // Imported input metadata is never caption text. Parsing spans
        // against an intentionally empty label would leave invalid ranges.
        if !input {
            layer.rich = crate::rich::Rich::parse(&layer, source);
        }
        layer.rotation = crate::rotation::Rotation::read(box_style, &layer);
        layer
    }
    pub fn blank(item: usize) -> Self {
        Self::read(item, &make_item(""))
    }
}
#[derive(Clone, Debug)]
pub struct Cue {
    pub id: String,
    pub group: String,
    pub index: usize,
    pub child: bool,
    pub accent: u32,
    pub notes: gpui::SharedString,
    pub text: gpui::SharedString,
    pub bg: String,
    pub layers: Arc<Vec<Layer>>,
    pub image: Option<PathBuf>,
    pub motion: Option<Arc<crate::actions::Motion>>,
    pub adjustment: Option<Arc<crate::filters::Plan>>,
    pub disabled: bool,
    pub delay: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Show {
    pub key: String,
    pub data: V,
    #[serde(skip)]
    pub cues: Vec<Arc<Cue>>,
    #[serde(skip)]
    pub groups: Vec<usize>,
}
fn text_of(item: &V) -> String {
    array(&item["lines"])
        .iter()
        .map(|line| {
            array(&line["text"])
                .iter()
                .map(|t| string(&t["value"]))
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn lines(s: &str, style: &str) -> V {
    V::Array(
        s.split('\n')
            .map(|value| json!({"align":"","text":[{"value":value,"style":style}]}))
            .collect(),
    )
}
pub(crate) fn make_item(s: &str) -> V {
    json!({"style":"top:88px;left:50px;height:904px;width:1820px;","align":"align-items:center;justify-content:center;text-align:center;","lines":lines(s,"font-size:92px;color:#ffffff;font-weight:bold;")})
}
impl Show {
    pub fn name(&self) -> &str {
        string(&self.data["name"])
    }
    pub fn layout(&self) -> &str {
        string(&self.data["settings"]["activeLayout"])
    }
    pub fn options(&self, c: &Cue) -> &V {
        let slide = &self.data["layouts"][self.layout()]["slides"][c.index];
        if c.child {
            &slide["children"][&c.id]
        } else {
            slide
        }
    }
    pub(crate) fn ensure_slide_editable(&self, cue: &Cue) -> Result<()> {
        let layout = &self.data["layouts"][self.layout()];
        let entry = &layout["slides"][cue.index];
        let parent = &self.data["slides"][crate::string(&entry["id"])];
        ensure!(
            self.data["locked"] != true
                && layout["locked"] != true
                && entry["locked"] != true
                && parent["locked"] != true
                && self.options(cue)["locked"] != true
                && self.data["slides"][&cue.id]["locked"] != true,
            "This slide, group or layout is locked"
        );
        Ok(())
    }
    pub fn transitions(&self, c: &Cue) -> [crate::transition::Transition; 2] {
        use crate::transition::Transition;
        let options = self.options(c);
        [
            Transition::read(&options["transition"], false),
            Transition::read(&options["mediaTransition"], true),
        ]
    }
    pub fn order(&mut self) -> &mut Vec<V> {
        let layout = self.layout().to_owned();
        self.data["layouts"][layout]["slides"]
            .as_array_mut()
            .expect("validated layout")
    }
    pub fn new(name: &str, slides: &[(&str, &str)]) -> Self {
        let layout = id();
        let mut s = Self {
            key: id(),
            data: json!({"name":name,"category":null,"settings":{"activeLayout":layout,"template":null},"timestamps":{"created":chrono::Utc::now().timestamp_millis(),"modified":null,"used":null},"meta":{},"slides":{},"layouts":{(layout):{"name":"Default","notes":"","slides":[]}},"media":{}}),
            cues: vec![],
            groups: vec![],
        };
        for &(g, text) in slides {
            s.append(g, text);
        }
        if slides.is_empty() {
            s.append("Intro", "");
        }
        s.compile().unwrap();
        s
    }
    pub fn append(&mut self, group: &str, text: &str) {
        let key = id();
        self.data["slides"][&key] = json!({"group":group,"color":format!("#{:06x}",group_color(group)),"settings":{},"notes":"","items":[make_item(text)]});
        self.order().push(json!({"id":key}));
    }
    pub fn compile(&mut self) -> Result<()> {
        let data = &self.data;
        ensure!(
            data["settings"].is_object()
                && data["slides"].is_object()
                && data["layouts"].is_object(),
            "Invalid show"
        );
        let order = data["layouts"]
            .get(self.layout())
            .and_then(|l| l["slides"].as_array())
            .context("Missing active layout")?;
        let mut cues: Vec<Arc<Cue>> = Vec::with_capacity(order.len());
        let mut seen = std::collections::HashMap::<&str, usize>::new();
        // Only a bare reference to a childless slide is context independent.
        // Inherited media still comes from the *current* position in the service.
        let mut simple = std::collections::HashMap::<&str, usize>::new();
        let mut groups = vec![];
        for field in ["media", "meta", "timestamps"] {
            ensure!(
                data[field].is_null() || data[field].is_object(),
                "Invalid {field}"
            );
        }
        let mut image = None;
        let mut motion = None;
        let mut media_filter: Option<Arc<crate::filters::Plan>> = None;
        for (index, entry) in order.iter().enumerate() {
            let key = entry["id"].as_str().context("Invalid slide reference")?;
            let bare = entry.as_object().is_some_and(|o| o.len() == 1);
            if bare && let Some(&from) = simple.get(key) {
                ensure!(cues.len() < 20000, "Too many slide references");
                let source = &cues[from];
                cues.push(Arc::new(Cue {
                    index,
                    image: image.clone(),
                    motion: motion.clone(),
                    adjustment: media_filter.clone(),
                    id: source.id.clone(),
                    group: source.group.clone(),
                    accent: source.accent,
                    text: source.text.clone(),
                    notes: source.notes.clone(),
                    layers: source.layers.clone(),
                    bg: source.bg.clone(),
                    child: false,
                    disabled: false,
                    delay: 0,
                }));
                continue;
            }
            let parent = &data["slides"][key];
            if bare && array(&parent["children"]).is_empty() {
                simple.insert(key, cues.len());
            }
            let raw = string(&parent["group"]);
            let group = if raw.is_empty() || raw == "." {
                string(&parent["globalGroup"])
            } else {
                raw
            };
            let group = group.replace('_', " ");
            let accent = color(string(&parent["color"]), group_color(&group));
            let child_ids = array(&parent["children"])
                .iter()
                .filter_map(|c| c.as_str().or_else(|| c[0].as_str()));
            for (i, k) in std::iter::once(key).chain(child_ids).enumerate() {
                let slide = &data["slides"][k];
                ensure!(slide.is_object(), "Broken slide reference {k}");
                let opts = if i == 0 { entry } else { &entry["children"][k] };
                ensure!(opts.is_null() || opts.is_object(), "Invalid slide options");
                ensure!(
                    slide["settings"].is_null() || slide["settings"].is_object(),
                    "Invalid slide settings"
                );
                ensure!(
                    entry["children"].is_null() || entry["children"].is_object(),
                    "Invalid child options"
                );
                // One set of text, position and font attributes per source slide.
                // Background, timer and disabled flags belong to each occurrence.
                let (layers, text, notes) = if let Some(&pos) = seen.get(k) {
                    let base = &cues[pos];
                    (base.layers.clone(), base.text.clone(), base.notes.clone())
                } else {
                    seen.insert(k, cues.len());
                    if i == 0 {
                        groups.push(cues.len());
                    }
                    for item in array(&slide["items"]) {
                        crate::table::validate(item)?;
                    }
                    let layers: Vec<_> = array(&slide["items"])
                        .iter()
                        .enumerate()
                        .filter(|(_, it)| {
                            let style = string(&it["style"]);
                            it["hidden"] != true
                                && it["disabled"] != true
                                && css(style, "display") != Some("none")
                                && css(style, "visibility") != Some("hidden")
                        })
                        .filter(|(_, it)| {
                            crate::camera_item::input(it)
                                || it["lines"].is_array()
                                || it["src"].is_string()
                                || it["style"].is_string()
                                || matches!(
                                    string(&it["type"]),
                                    "icon"
                                        | "visualizer"
                                        | "captions"
                                        | "clock"
                                        | "qr_code"
                                        | "table"
                                        | "chart"
                                        | "timer"
                                        | "slide_tracker"
                                        | "metronome"
                                        | "weather"
                                        | "events"
                                        | "variable"
                                )
                        })
                        .filter_map(|(j, it)| {
                            let l = Layer::read(j, it);
                            (l.camera.is_some()
                                || l.video.is_some()
                                || l.image.is_some()
                                || l.panel.is_some()
                                || l.editable
                                || l.widget.is_some())
                            .then_some(l)
                        })
                        .collect();
                    let text = layers
                        .iter()
                        .filter(|layer| {
                            !layer.text.is_empty()
                                || !slide["items"][layer.item]["gpuiShape"].is_string()
                        })
                        .filter(|layer| layer.panel.as_ref().is_none_or(|p| p.opacity > 0.))
                        .filter_map(crate::table::plain)
                        .collect::<Vec<_>>()
                        .join("\n");
                    (
                        Arc::new(layers),
                        text.into(),
                        gpui::SharedString::new(string(&slide["notes"])),
                    )
                };
                let disabled = opts["disabled"] == true || entry["disabled"] == true;
                let prior = disabled.then(|| (image.clone(), motion.clone(), media_filter.clone()));
                let mut transient = false;
                if let Some(key) = opts["background"].as_str() {
                    let media = &data["media"][key];
                    image = media["path"]
                        .as_str()
                        .or(media["id"].as_str())
                        .map(PathBuf::from)
                        .filter(|p| local_file(p));
                    motion = image
                        .as_deref()
                        .and_then(|p| crate::actions::Motion::read(media, p));
                    if motion.is_some() {
                        image = None;
                    }
                    media_filter = if image.is_some() || motion.is_some() {
                        crate::filters::Plan::media(media)
                    } else {
                        None
                    };
                    transient = media["loop"] == false || media["videoType"] == "foreground";
                }
                if crate::actions::has(opts, "clear_background", "clearBackground") {
                    image = None;
                    motion = None;
                    media_filter = None;
                }
                let bg = opts["color"]
                    .as_str()
                    .or(slide["settings"]["color"].as_str())
                    .or(data["gpuiBackground"].as_str())
                    .unwrap_or("#000000");
                ensure!(cues.len() < 20000, "Too many slide references");
                cues.push(Arc::new(Cue {
                    id: k.into(),
                    group: group.clone(),
                    accent,
                    index,
                    child: i > 0,
                    notes,
                    text,
                    bg: bg.into(),
                    layers,
                    image: image.clone(),
                    motion: motion.clone(),
                    adjustment: crate::filters::Plan::combine(
                        media_filter.as_ref(),
                        string(&opts["filter"]),
                    ),
                    disabled,
                    delay: opts["nextTimer"].as_u64().unwrap_or(0),
                }));
                if let Some(prior) = prior {
                    (image, motion, media_filter) = prior;
                } else if transient {
                    image = None;
                    motion = None;
                    media_filter = None;
                }
            }
        }
        ensure!(!cues.is_empty(), "Empty layout");
        self.cues = cues;
        self.groups = groups;
        Ok(())
    }
    pub fn set_image(&mut self, c: &Cue, path: Option<&Path>) {
        let key = id();
        if let Some(p) = path {
            self.data["media"][&key] = json!({"path":p,"name":p.file_stem().unwrap_or_default().to_string_lossy(),"videoType":"background"});
        }
        let entry = &mut self.order()[c.index];
        let opt = if c.child {
            &mut entry["children"][&c.id]
        } else {
            entry
        };
        opt["background"] = json!(if path.is_some() { key } else { "".into() });
    }
    pub fn edit(
        &mut self,
        c: &Cue,
        layer: &Layer,
        group: &str,
        notes: &str,
        styled: bool,
    ) -> Result<()> {
        let text = &layer.text;
        let parent = string(&self.order()[c.index]["id"]).to_owned();
        ensure!(
            self.data["slides"][&c.id]["locked"] != true,
            "This slide is locked"
        );
        let g = &mut self.data["slides"][&parent];
        ensure!(g["locked"] != true, "This group is locked");
        if group != c.group {
            if let Some(slide) = g.as_object_mut() {
                slide.remove("globalGroup");
            }
            g["group"] = json!(group);
            g["color"] = json!(format!("#{:06x}", group_color(group)));
        }
        let slide = &mut self.data["slides"][&c.id];
        slide["notes"] = json!(notes);
        if slide["items"].is_null() {
            slide["items"] = json!([]);
        }
        let items = slide["items"].as_array_mut().context("Invalid items")?;
        if layer.item == items.len() {
            items.push(make_item(text));
        }
        let item = items.get_mut(layer.item).context("Missing text box")?;
        if item["type"] == "table" {
            return Ok(());
        }
        ensure!(item["lines"].is_array(), "Select a text box");
        crate::formatting::update(item, layer, styled);
        Ok(())
    }
    pub fn parse(raw: &str) -> Result<Self> {
        let (key, data): (String, V) = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
        let mut s = Self {
            key,
            data,
            cues: vec![],
            groups: vec![],
        };
        s.compile()?;
        Ok(s)
    }
    pub fn export(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&(&self.key, &self.data))?)
    }
    pub fn load(path: &Path) -> Result<Self> {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        match ext(path).as_str() {
            "show" => Self::parse(&std::fs::read_to_string(path)?),
            "txt" => crate::text::text_show(&name, &std::fs::read_to_string(path)?, false),
            "xml" | "opensong" => crate::text::xml_show(&name, &std::fs::read_to_string(path)?),
            "png" | "jpg" | "jpeg" | "webp" | "gif" => {
                let mut s = Self::new(&name, &[("Image", "")]);
                let c = s.cues[0].clone();
                s.set_image(&c, Some(path));
                s.compile()?;
                Ok(s)
            }
            _ => anyhow::bail!("Select a .show, .txt or image file"),
        }
    }
}
pub fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Project {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interchange_data: Option<Arc<V>>,
    pub name: String,
    pub shows: Vec<Arc<Show>>,
    #[serde(default)]
    pub media: Vec<PathBuf>,
    #[serde(default)]
    pub audio: Vec<PathBuf>,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub agenda: String,
    #[serde(default)]
    pub overlays: Vec<crate::overlays::Card>,
    #[serde(default = "default_columns")]
    pub cols: usize,
}
fn default_columns() -> usize {
    4
}
impl Project {
    pub fn empty() -> Self {
        Self {
            interchange_data: None,
            name: "Untitled project".into(),
            date: chrono::Local::now().format("%Y-%m-%d").to_string(),
            agenda: String::new(),
            shows: vec![Arc::new(Show::new("New show", &[]))],
            cols: 4,
            media: vec![],
            audio: vec![],
            overlays: vec![],
        }
    }
    pub fn example() -> Self {
        let mut main = Show::new(
            "A place to belong",
            &[
                ("Intro", "A place to belong"),
                ("Verse 1", "The doors are open\nCome in from the cold"),
                ("Verse 2", "Bring every question\nBring every hope"),
                (
                    "Chorus",
                    "There’s room at the table\nThere’s a place for you",
                ),
                ("Verse 3", "One voice is quiet\nTogether we sing"),
                ("Bridge", "All of our stories\nAre woven together"),
                ("Tag", "Here, we belong"),
                ("Outro", "Welcome home"),
            ],
        );
        let order = main.order();
        let original = order.clone();
        *order = [0, 1, 2, 3, 4, 3, 5, 5, 3, 6, 6, 7]
            .map(|i| original[i].clone())
            .into();
        main.data["gpuiBackground"] = json!("night");
        let first = main.cues[0].id.clone();
        main.data["slides"][first]["notes"] = json!("Welcome everyone before the first verse.");
        main.compile().unwrap();
        let mut shows = vec![Arc::new(main)];
        for (name, slides) in [
            (
                "Welcome",
                vec![
                    ("Welcome", "Welcome\nWe’re glad you’re here"),
                    ("Info", "Please silence your phone"),
                    ("Intro", "Let’s begin together"),
                ],
            ),
            (
                "Announcements",
                vec![
                    ("Community", "This week"),
                    ("Gathering", "Community dinner\nWednesday · 6 PM"),
                    ("Youth", "Youth night\nFriday · 7 PM"),
                ],
            ),
            (
                "Reading",
                vec![
                    ("Reading", "A moment of reflection"),
                    ("Prayer", "Let us pray"),
                ],
            ),
            (
                "Closing",
                vec![
                    ("Outro", "Thank you for joining us"),
                    ("End", "See you next Sunday"),
                ],
            ),
        ] {
            let mut s = Show::new(name, &slides);
            s.data["gpuiBackground"] = json!("night");
            s.compile().unwrap();
            shows.push(Arc::new(s));
        }
        shows.swap(0, 1);
        Self {
            interchange_data: None,
            name: "Sunday service".into(),
            shows,
            media: vec![],
            audio: vec![],
            date: chrono::Local::now().format("%Y-%m-%d").to_string(),
            agenda: String::new(),
            overlays: vec!["Welcome".into(), "Please silence your phone".into()],
            cols: 4,
        }
    }
    pub fn read(path: &Path) -> Result<Self> {
        let mut file = std::fs::File::open(path)?;
        // Slice deserialization avoids a Read call for every input byte. Keep a
        // streaming path for large sessions so the input buffer stays bounded.
        let len = file.metadata()?.len();
        let mut p: Self = if len <= 16 * 1024 * 1024 {
            use std::io::Read;
            let mut bytes = Vec::with_capacity(len as usize);
            file.read_to_end(&mut bytes)?;
            serde_json::from_slice(&bytes)?
        } else {
            serde_json::from_reader(std::io::BufReader::with_capacity(65536, file))?
        };
        ensure!(!p.shows.is_empty(), "Empty project");
        p.media.retain(|p| local_file(p));
        p.audio.retain(|p| local_file(p));
        p.cols = p.cols.clamp(1, 8);
        for s in &mut p.shows {
            Arc::make_mut(s).compile()?;
        }
        Ok(p)
    }
}
pub fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    atomic_write(path, |f| Ok(f.write_all(bytes)?))
}
pub fn save_json(path: &Path, data: &impl Serialize) -> Result<()> {
    use std::io::{BufWriter, Write};
    atomic_write(path, |f| {
        let mut writer = BufWriter::with_capacity(65536, f);
        serde_json::to_writer(&mut writer, data)?;
        writer.flush()?;
        Ok(())
    })
}
fn atomic_write(path: &Path, write: impl FnOnce(&mut std::fs::File) -> Result<()>) -> Result<()> {
    let dir = path.parent().context("Missing destination")?;
    std::fs::create_dir_all(dir)?;
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    write(f.as_file_mut())?;
    f.as_file().sync_all()?;
    f.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn child_lock_prevents_edits_without_partial_changes() {
        let mut s = Show::new("Order", &[("A", "Parent"), ("B", "Child")]);
        let parent = s.cues[0].id.to_string();
        let child = s.cues[1].id.to_string();
        s.data["slides"][&parent]["children"] = json!([child]);
        s.data["slides"][&child]["locked"] = json!(true);
        s.order().truncate(1);
        s.compile().unwrap();
        let before = s.export().unwrap();
        let c = s.cues[1].clone();
        let mut format = (*c.layers)[0].clone();
        format.text = "Override".into();
        assert!(s.edit(&c, &format, "Modified", "Private", false).is_err());
        assert_eq!(s.export().unwrap(), before);
    }

    #[test]
    fn hidden_items_are_retained_in_source_but_do_not_enter_projected_text() {
        let mut show = Show::new("Service", &[("Intro", "WELCOME")]);
        let key = show.cues[0].id.clone();
        let items = show.data["slides"][&key]["items"].as_array_mut().unwrap();
        for attr in ["disabled", "hidden", "display", "visibility", "opacity"] {
            let mut private = make_item("SECRET");
            if attr == "hidden" || attr == "disabled" {
                private[attr] = true.into();
            } else {
                private["style"] = match attr {
                    "display" => "display:none",
                    "visibility" => "visibility:hidden",
                    _ => "opacity:0",
                }
                .into();
            }
            items.insert(0, private)
        }
        show.compile().unwrap();
        assert_eq!(show.cues[0].text, "WELCOME");
        assert_eq!(show.cues[0].layers.last().unwrap().item, 5);
        assert_eq!(
            show.data["slides"][&key]["items"].as_array().unwrap().len(),
            6
        );
    }

    #[test]
    fn itemless_slides_accept_their_first_text_box() {
        let mut s = Show::new("Order", &[("Break", "")]);
        let key = s.cues[0].id.to_string();
        s.data["slides"][&key]
            .as_object_mut()
            .unwrap()
            .remove("items");
        s.compile().unwrap();
        let cue = s.cues[0].clone();
        let mut layer = Layer::blank(0);
        layer.text = "Return at 12".into();
        s.edit(&cue, &layer, "Break", "", false).unwrap();
        s.compile().unwrap();
        assert_eq!(s.cues[0].text, "Return at 12");
    }

    #[test]
    fn damaged_show_fields_can_be_rejected_or_safely_edited() {
        // Mutation corpus for the load -> compile -> edit -> reload path.
        let mut s = Show::new("Service", &[("Intro", "Welcome 🌎"), ("Verse", "Next")]);
        s.order()[0]["transition"] = json!({"type":"slide","duration":450});
        let base = serde_json::to_value((&s.key, &s.data)).unwrap();
        fn collect(v: &V, p: &str, paths: &mut Vec<String>) {
            paths.push(p.into());
            if let Some(children) = v.as_object() {
                for (k, child) in children {
                    collect(child, &format!("{p}/{k}"), paths);
                }
            }
            if let Some(children) = v.as_array() {
                for (i, child) in children.iter().enumerate() {
                    collect(child, &format!("{p}/{i}"), paths);
                }
            }
        }
        let mut paths = vec![];
        collect(&base, "", &mut paths);
        for path in paths {
            for invalid in [
                V::Null,
                json!({}),
                json!([]),
                json!(false),
                json!(-1),
                json!("坏"),
                json!(1e200),
            ] {
                let mut corrupted = base.clone();
                *corrupted.pointer_mut(&path).unwrap() = invalid;
                let Ok(mut opened) = Show::parse(&corrupted.to_string()) else {
                    continue;
                };
                for cue in opened.cues.clone() {
                    let mut layer = cue
                        .layers
                        .first()
                        .cloned()
                        .unwrap_or_else(|| Layer::blank(0));
                    layer.text = "Edited α\n第二".into();
                    if opened.edit(&cue, &layer, "Intro", "Note", true).is_ok() {
                        opened.compile().unwrap();
                        Show::parse(&String::from_utf8(opened.export().unwrap()).unwrap()).unwrap();
                    }
                }
            }
        }
    }

    use super::*;
    #[test]
    fn partial_writes_do_not_replace_existing_session() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("service.fsproject");
        let p = Project::example();
        save_json(&path, &p).unwrap();
        assert!(
            atomic_write(&path, |file| {
                file.write_all(b"{")?;
                anyhow::bail!("injected failure")
            })
            .is_err()
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            serde_json::to_vec(&p).unwrap()
        );
        assert_eq!(Project::read(&path).unwrap().shows[1].cues.len(), 12);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
    #[test]
    fn repeated_plain_cues_inherit_the_correct_media_and_options() {
        let mut doc = Show::new("Order", &[("Intro", "First"), ("Section", "Middle")]);
        let a = doc.order()[0].clone();
        let b = doc.order()[1].clone();
        let mut muted = a.clone();
        muted["disabled"] = json!(true);
        muted["nextTimer"] = json!(4);
        let mut bg = b.clone();
        bg["background"] = json!("bg");
        doc.data["media"]["bg"] = json!({"path":"new.jpg"});
        let mut clear = b.clone();
        clear["actions"] = json!({"clearBackground":true});
        *doc.order() = vec![a.clone(), bg, muted, a.clone(), clear, a];
        doc.compile().unwrap();
        assert!(doc.cues[0].image.is_none());
        assert_eq!(doc.cues[3].image.as_deref(), Some(Path::new("new.jpg")));
        assert!(doc.cues[5].image.is_none());
        assert!(doc.cues[2].disabled);
        assert!(!doc.cues[3].disabled);
        assert_eq!(doc.cues[2].delay, 4);
        assert_eq!(doc.cues[3].delay, 0);
        assert_eq!(doc.cues[3].index, 3);
        assert!(Arc::ptr_eq(&doc.cues[0].layers, &doc.cues[5].layers));
    }
    #[test]
    fn imports_freeshow_layout() {
        let data = json!(["id",{"name":"Import","settings":{"activeLayout":"second"},
            "media":{"bg":{"path":"slide.jpg"}},
            "layouts":{"first":{"slides":[]},"second":{"slides":[{"id":"v","background":"bg","children":{"c":{"nextTimer":4}}},{"id":"v","disabled":true}]}},
            "slides":{"v":{"group":"Verse","children":["c"],"items":[{"lines":[{"text":[{"value":"a"},{"value":"b"}]},{"text":[{"value":"c"}]}]}]},"c":{"items":[],"notes":"test"}}}]);
        let s = Show::parse(&data.to_string()).unwrap();
        assert_eq!(s.cues.len(), 4);
        assert_eq!(s.cues[0].text, "ab\nc");
        assert_eq!(s.cues[1].image.as_deref(), Some(Path::new("slide.jpg")));
        assert_eq!(s.cues[1].delay, 4);
        assert!(s.cues[3].disabled);
        assert_eq!(
            serde_json::from_slice::<V>(&s.export().unwrap()).unwrap(),
            data
        );
    }
    #[test]
    fn linked_edits_leave_live_snapshot_and_other_items_intact() {
        let mut s = Show::new("Test", &[("Chorus", "Original")]);
        let c = s.cues[0].clone();
        let other = json!({"type":"media","src":"x.png"});
        s.data["slides"][&c.id]["items"]
            .as_array_mut()
            .unwrap()
            .push(other.clone());
        s.order().push(json!({"id":c.id}));
        let mut layer = c.layers[0].clone();
        layer.text = "Updated".into();
        s.edit(&c, &layer, "Intro", "Note", false).unwrap();
        s.compile().unwrap();
        assert_eq!(s.cues[1].text, "Updated");
        assert_eq!(c.text, "Original");
        assert_eq!(s.data["slides"][&c.id]["items"][1], other);
    }
    #[test]
    fn restricts_automatic_media_loads() {
        assert!(local_file(Path::new(r"C:\media\name.jpg")));
        assert!(local_file(Path::new("/music/file.mp3")));
        assert!(!local_file(Path::new(r"\\server\share\image.png")));
        assert!(!local_file(Path::new("//server/share/image.png")));
        assert!(!local_file(Path::new(r"\/server/share/image.png")));
    }
    #[test]
    fn rejects_dangling_refs() {
        let mut s = Show::new("test", &[]);
        s.order().push(json!({"id":"bad"}));
        assert!(s.compile().is_err());
        assert!(Show::parse("{}").is_err());
    }
    #[test]
    fn repeated_large_slides_share_notes_and_audience_text() {
        let long = "Word ".repeat(10_000);
        let mut s = Show::new("Reading", &[("Text", &long)]);
        s.data["slides"][&s.cues[0].id]["notes"] = json!(long);
        *s.order() = vec![s.order()[0].clone(); 1000];
        s.compile().unwrap();
        let first = &s.cues[0];
        for cue in &s.cues {
            assert_eq!(first.text.as_ptr(), cue.text.as_ptr());
            assert_eq!(first.notes.as_ptr(), cue.notes.as_ptr());
            assert!(Arc::ptr_eq(&first.layers, &cue.layers));
        }
    }
    #[test]
    fn project_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("service.fsproject");
        let p = Project::example();
        for _ in 0..2 {
            save(&path, &serde_json::to_vec(&p).unwrap()).unwrap();
        }
        let read = Project::read(&path).unwrap();
        assert_eq!(read.shows[1].cues.len(), 12);
        assert_eq!(read.shows[1].cues[0].bg, "night");
    }
    #[test]
    fn imports_text_with_windows_line_breaks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.txt");
        save(&path, b"one\r\ntwo\r\n\r\nthree").unwrap();
        let s = Show::load(&path).unwrap();
        assert_eq!(s.cues.len(), 2);
        assert_eq!(s.cues[0].text, "one\ntwo");
    }
}

#[cfg(test)]
#[test]
#[ignore = "timing probe, run with --release --ignored --nocapture"]
fn layout_benchmark() {
    use std::time::Instant;
    let mut s = Show::new(
        "Service",
        &[
            ("Verse", "The doors are open\nCome in from the cold"),
            (
                "Chorus",
                "There’s room at the table\nThere’s a place for you",
            ),
            ("Bridge", "All of our stories\nAre woven together"),
        ],
    );
    let refs = s.order().clone();
    *s.order() = refs.into_iter().cycle().take(5000).collect();
    let mut samples = [0u128; 21];
    for elapsed in &mut samples {
        let now = Instant::now();
        s.compile().unwrap();
        *elapsed = now.elapsed().as_micros();
        assert_eq!(s.cues.len(), 5000);
    }
    samples.sort();
    println!(
        "5,000 layout references, median over 21 compiles: {} µs",
        samples[10]
    );
}

#[cfg(test)]
#[test]
fn projects_with_missing_optional_preferences_keep_their_own_cues() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("simple.fsproject");
    let doc = Show::new("Only", &[("First", "Actual file content")]);
    std::fs::write(
        &path,
        serde_json::to_vec(&json!({"name":"My project","shows":[doc]})).unwrap(),
    )
    .unwrap();
    let p = Project::read(&path).unwrap();
    assert_eq!(p.cols, 4);
    assert_eq!(p.shows[0].cues[0].text, "Actual file content");
    assert!(p.media.is_empty() && p.audio.is_empty() && p.overlays.is_empty());
    for bad in [
        json!({"name":"Broken"}),
        json!({"name":"Broken","shows":[]}),
    ] {
        std::fs::write(&path, serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(Project::read(&path).is_err());
    }
}
