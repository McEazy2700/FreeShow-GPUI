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
fn css<'a>(style: &'a str, key: &str) -> Option<&'a str> {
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
        .find(|(g, _)| group.to_lowercase().starts_with(&g.to_lowercase()))
        .map_or(0xf0008c, |g| g.1)
}

#[derive(Clone, Debug)]
pub struct Cue {
    pub id: String,
    pub group: String,
    pub index: usize,
    pub child: bool,
    pub accent: u32,
    pub notes: String,
    pub text: String,
    pub bg: String,
    pub fg: u32,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub align: String,
    pub image: Option<PathBuf>,
    pub disabled: bool,
    pub delay: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Show {
    pub key: String,
    pub data: V,
    #[serde(skip)]
    pub cues: Vec<Arc<Cue>>,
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
fn make_item(s: &str) -> V {
    json!({"style":"top:88px;left:50px;height:904px;width:1820px;","align":"align-items:center;justify-content:center;text-align:center;","lines":lines(s,"font-size:92px;color:#ffffff;font-weight:bold;")})
}
impl Show {
    pub fn name(&self) -> &str {
        string(&self.data["name"])
    }
    pub fn layout(&self) -> &str {
        string(&self.data["settings"]["activeLayout"])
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
        let mut cues = vec![];
        let mut image = None;
        for (index, entry) in order.iter().enumerate() {
            let key = entry["id"].as_str().context("Invalid slide reference")?;
            let parent = &data["slides"][key];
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
                let items = array(&slide["items"]);
                let text = items
                    .iter()
                    .filter(|it| it["lines"].is_array())
                    .map(text_of)
                    .collect::<Vec<_>>()
                    .join("\n");
                let first = items
                    .iter()
                    .find(|it| it["lines"].is_array())
                    .unwrap_or(&V::Null);
                let style = string(&first["lines"][0]["text"][0]["style"]);
                let size = css(style, "font-size")
                    .and_then(|s| s.trim_end_matches("px").parse::<f32>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or(92.)
                    .clamp(16., 270.);
                if let Some(bg) = opts["background"].as_str() {
                    image = data["media"][bg]["path"].as_str().map(PathBuf::from);
                }
                let bg = opts["color"]
                    .as_str()
                    .or(slide["settings"]["color"].as_str())
                    .or(data["gpuiBackground"].as_str())
                    .unwrap_or("#000000");
                let disabled = opts["disabled"] == true || entry["disabled"] == true;
                ensure!(cues.len() < 20000, "Too many slide references");
                cues.push(Arc::new(Cue {
                    id: k.into(),
                    group: group.clone(),
                    accent,
                    index,
                    child: i > 0,
                    notes: string(&slide["notes"]).into(),
                    text,
                    bg: bg.into(),
                    fg: color(css(style, "color").unwrap_or(""), 0xffffff),
                    size,
                    bold: matches!(
                        css(style, "font-weight"),
                        Some("bold" | "700" | "800" | "900")
                    ),
                    italic: css(style, "font-style") == Some("italic"),
                    align: css(string(&first["align"]), "text-align")
                        .unwrap_or("center")
                        .into(),
                    image: image.clone(),
                    disabled,
                    delay: opts["nextTimer"].as_u64().unwrap_or(0),
                }));
            }
        }
        ensure!(!cues.is_empty(), "Empty layout");
        self.cues = cues;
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
    pub fn editable_text(&self, c: &Cue) -> String {
        array(&self.data["slides"][&c.id]["items"])
            .iter()
            .find(|it| it["lines"].is_array())
            .map(text_of)
            .unwrap_or_default()
    }
    pub fn edit(
        &mut self,
        c: &Cue,
        text: &str,
        group: &str,
        notes: &str,
        style: Option<&str>,
        align: Option<&str>,
    ) -> Result<()> {
        let parent = string(&self.order()[c.index]["id"]).to_owned();
        let g = &mut self.data["slides"][&parent];
        ensure!(g["locked"] != true, "This group is locked");
        if group != c.group {
            g["group"] = json!(group);
            g["color"] = json!(format!("#{:06x}", group_color(group)));
        }
        let slide = &mut self.data["slides"][&c.id];
        slide["notes"] = json!(notes);
        let items = slide["items"].as_array_mut().context("Invalid items")?;
        if let Some(item) = items.iter_mut().find(|it| it["lines"].is_array()) {
            if text_of(item) != text || style.is_some() {
                let old = string(&item["lines"][0]["text"][0]["style"]);
                item["lines"] = lines(text, style.unwrap_or(old));
            }
            if let Some(align) = align {
                item["align"] = json!(format!(
                    "align-items:center;justify-content:center;text-align:{align};"
                ));
            }
        } else if !text.is_empty() {
            items.push(make_item(text));
        }
        Ok(())
    }
    pub fn parse(raw: &str) -> Result<Self> {
        let (key, data): (String, V) = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
        let mut s = Self {
            key,
            data,
            cues: vec![],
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
            "txt" => {
                let content = std::fs::read_to_string(path)?.replace("\r\n", "\n");
                let slides = content
                    .split("\n\n")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| ("Verse", s))
                    .collect::<Vec<_>>();
                Ok(Self::new(&name, &slides))
            }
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
    pub name: String,
    pub shows: Vec<Arc<Show>>,
    pub media: Vec<PathBuf>,
    pub audio: Vec<PathBuf>,
    pub date: String,
    pub agenda: String,
    pub overlays: Vec<String>,
    pub cols: usize,
}
impl Project {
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
        let mut p: Self =
            serde_json::from_reader(std::io::BufReader::new(std::fs::File::open(path)?))?;
        ensure!(!p.shows.is_empty(), "Empty project");
        p.cols = p.cols.clamp(1, 8);
        for s in &mut p.shows {
            Arc::make_mut(s).compile()?;
        }
        Ok(p)
    }
}
pub fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let dir = path.parent().context("Missing destination")?;
    std::fs::create_dir_all(dir)?;
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    f.write_all(bytes)?;
    f.as_file().sync_all()?;
    f.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
        s.edit(&c, "Updated", "Intro", "Note", None, None).unwrap();
        s.compile().unwrap();
        assert_eq!(s.cues[1].text, "Updated");
        assert_eq!(c.text, "Original");
        assert_eq!(s.data["slides"][&c.id]["items"][1], other);
    }
    #[test]
    fn rejects_dangling_refs() {
        let mut s = Show::new("test", &[]);
        s.order().push(json!({"id":"bad"}));
        assert!(s.compile().is_err());
        assert!(Show::parse("{}").is_err());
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
