//! FreeShow .fstemplate supports both plain template objects and wrapped
//! documents with optional ZIP assets. Keep the full imported document on disk.
//! Applying one copies visual attributes only, never executable behaviors.
#[path = "../api/content/templates.rs"]
mod api;
use crate::{Show, V, id, json, local_file, project::archive, save, string};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{Read, Seek},
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub(super) struct Template {
    raw: V,
    file: Option<PathBuf>,
}
fn copy_keys(target: &mut V, source: &V, keys: &[&str]) {
    for &key in keys {
        if let Some(v) = source.get(key) {
            target[key] = v.clone();
        }
    }
}
const BOX: &[&str] = &[
    "style", "align", "fit", "filter", "flipped", "flippedY", "blend", "textFit", "list",
];
fn safe_name(input: &str) -> Result<&str> {
    let name = input.trim();
    ensure!(
        !name.is_empty() && name.chars().count() <= 100 && !name.chars().any(char::is_control),
        "Use a name with 1 to 100 characters"
    );
    Ok(name)
}

fn capture(item: &V) -> V {
    let mut visual = json!({});
    copy_keys(&mut visual, item, BOX);
    if let Some(lines) = item["lines"].as_array() {
        // Even the local template omits lyrics, private notes, actions,
        // chords and any show-specific dynamic text or variable bindings.
        visual["lines"] = V::Array(
            lines
                .iter()
                .map(|line| {
                    let style = string(&line["text"][0]["style"]);
                    json!({"align":string(&line["align"]),"text":[{"style":style,"value":""}]})
                })
                .collect(),
        );
    } else {
        copy_keys(&mut visual, item, &["src", "type"]);
    }
    visual
}

impl Template {
    pub(super) fn parse(mut raw: V) -> Result<Self> {
        ensure!(raw.is_object(), "Expected FreeShow template JSON");
        if raw.get("template").is_none() {
            raw = json!({"template":raw});
        }
        let doc = &mut raw["template"];
        let items = doc["items"]
            .as_array()
            .context("Template has no item list")?;
        ensure!(
            items.len() <= 256 && items.iter().all(V::is_object),
            "Invalid template items"
        );
        ensure!(
            doc["settings"].is_null() || doc["settings"].is_object(),
            "Invalid template settings"
        );
        safe_name(string(&doc["name"]))?;
        ensure!(string(&doc["id"]).len() <= 256, "Invalid template ID");
        ensure!(
            string(&doc["settings"]["backgroundColor"]).len() <= 128,
            "Invalid template color"
        );
        if string(&doc["id"]).is_empty() {
            doc["id"] = json!(id());
        }
        Ok(Self { raw, file: None })
    }
    pub fn from_slide(show: &Show, key: &str, name: &str) -> Result<Self> {
        let slide = &show.data["slides"][key];
        let items = slide["items"]
            .as_array()
            .context("No items on slide")?
            .iter()
            .filter(|item| item["lines"].is_array() || item["src"].is_string())
            .map(capture)
            .collect::<Vec<_>>();
        let mut settings = json!({});
        if let Some(color) = slide["settings"]["color"]
            .as_str()
            .or(show.data["gpuiBackground"].as_str())
        {
            settings["backgroundColor"] = json!(color);
        }
        if let Some(cue) = show.cues.iter().find(|c| c.id == key)
            && show.options(cue)["background"].is_string()
            && let Some(path) = cue.image.as_ref()
            && image_path(path)
        {
            settings["backgroundPath"] = json!(path);
        }
        ensure!(
            !items.is_empty()
                || settings["backgroundColor"].is_string()
                || settings["backgroundPath"].is_string(),
            "No reusable styles on slide"
        );
        Self::parse(
            json!({"name":safe_name(name)?,"items":items,"settings":settings,"category":null,"color":null,"id":id()}),
        )
    }
    pub fn audience(&self) -> Result<crate::styles::StyleTemplate> {
        crate::styles::StyleTemplate::read(&self.raw["template"])
    }
    pub(super) fn group_id(&self) -> &str {
        string(&self.raw["template"]["id"])
    }
    pub fn name(&self) -> &str {
        string(&self.raw["template"]["name"])
    }
    pub fn color(&self) -> &str {
        let t = &self.raw["template"];
        t["settings"]["backgroundColor"]
            .as_str()
            .or(t["color"].as_str())
            .unwrap_or("#303649")
    }
    pub fn preview(&self) -> (u32, bool, bool) {
        let items = self.raw["template"]["items"].as_array().unwrap();
        if let Some(item) = items.iter().find(|item| item["lines"].is_array()) {
            let layer = crate::show::Layer::read(0, item);
            (layer.fg, layer.bold, layer.italic)
        } else {
            (0xffffff, false, false)
        }
    }
    pub fn rename(&mut self, name: &str) -> Result<()> {
        self.raw["template"]["name"] = json!(safe_name(name)?);
        self.raw["template"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
        Ok(())
    }
    pub fn install(&mut self, folder: &Path) -> Result<()> {
        fs::create_dir_all(folder)?;
        let dest = self
            .file
            .clone()
            .unwrap_or_else(|| folder.join(format!("{}.fstemplate", id())));
        let bytes = serde_json::to_vec(&self.raw)?;
        ensure!(
            bytes.len() <= 8 * 1024 * 1024,
            "Template data exceeds 8 MiB"
        );
        save(&dest, &bytes)?;
        self.file = Some(dest);
        Ok(())
    }
    pub fn catalog(folder: &Path) -> Result<(Vec<Self>, usize)> {
        let mut templates = vec![];
        let mut skipped = 0;
        if folder.try_exists()? {
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                let path = entry.path();
                if !entry.file_type()?.is_file() || crate::ext(&path) != "fstemplate" {
                    continue;
                }
                match Self::read_json(&path) {
                    Ok(mut t) => {
                        t.file = Some(path);
                        templates.push(t);
                    }
                    Err(_) => skipped += 1,
                }
            }
        }
        templates.sort_by_cached_key(|t| t.name().to_lowercase());
        Ok((templates, skipped))
    }
    fn read_json(path: &Path) -> Result<Self> {
        Self::parse(serde_json::from_str(&crate::text::read(path, 8)?)?)
    }
    pub fn import(folder: &Path, path: &Path) -> Result<Self> {
        let mut f = fs::File::open(path)?;
        let mut magic = [0; 2];
        f.read_exact(&mut magic)?;
        f.rewind()?;
        let mut stage = None;
        let mut template = if &magic == b"PK" {
            fs::create_dir_all(folder)?;
            let dir = tempfile::Builder::new()
                .prefix("assets-")
                .tempdir_in(folder)?;
            let data = futures::executor::block_on(archive::unpack(f, dir.path()))?;
            stage = Some(dir);
            Self::parse(data)?
        } else {
            Self::read_json(path)?
        };
        template.install(folder)?;
        if let Some(temp) = stage {
            let _ = temp.keep();
        }
        Ok(template)
    }
    pub fn export(&self, path: &Path, packed: bool) -> Result<()> {
        ensure!(
            self.file.as_deref() != Some(path),
            "Choose a file outside the template library"
        );
        let mut doc = self.raw.clone();
        if packed {
            futures::executor::block_on(archive::pack(doc, path))?;
        } else {
            doc.as_object_mut().unwrap().remove("files");
            save(path, &serde_json::to_vec(&doc)?)?;
        }
        Ok(())
    }
    pub fn apply(&self, show: &Show, slide: Option<&str>) -> Result<Show> {
        super::guard::check(show, slide)?;
        let mut result = show.clone();
        let template = &self.raw["template"];
        let settings = &template["settings"];
        let items = template["items"].as_array().unwrap();
        let text = items
            .iter()
            .filter(|item| item["lines"].is_array())
            .collect::<Vec<_>>();
        let media = items
            .iter()
            .filter(|item| item["src"].is_string() && !item["lines"].is_array())
            .collect::<Vec<_>>();
        let mode = string(&settings["mode"]);
        let mut total = 0usize;
        let mut affected = 0;
        if mode != "text"
            && let Some(path) = settings["backgroundPath"]
                .as_str()
                .filter(|p| !p.is_empty())
        {
            let path = Path::new(path);
            ensure!(local_file(path), "Network image references are disabled");
            if image_path(path) {
                let key = id();
                for cue in &show.cues {
                    if slide.is_some_and(|s| cue.id != s)
                        || !show.options(cue)["background"].is_null()
                    {
                        continue;
                    }
                    let entry = &mut result.order()[cue.index];
                    let opts = if cue.child {
                        &mut entry["children"][&cue.id]
                    } else {
                        entry
                    };
                    opts["background"] = json!(key);
                    affected += 1;
                }
                if affected > 0 {
                    result.data["media"][&key] = json!({"path":path,"type":"image","videoType":"background","name":path.file_stem().unwrap_or_default().to_string_lossy()});
                }
            }
        }
        let slides = result.data["slides"]
            .as_object_mut()
            .context("Missing slides")?;
        for (key, target) in slides.iter_mut() {
            if slide.is_some_and(|s| key != s) {
                continue;
            }
            if target["items"].is_null() {
                target["items"] = json!([]);
            }
            let mut ti = 0;
            let mut mi = 0;
            let to = target["items"]
                .as_array_mut()
                .context("Invalid slide items")?;
            for item in to.iter_mut() {
                if item["lines"].is_array() {
                    if let Some(style) = text.get(ti).or_else(|| text.last()) {
                        ensure!(
                            item["locked"] != true,
                            "Template would change a locked text box"
                        );
                        apply_text(item, style, mode, &mut total)?;
                        affected += 1;
                    }
                    ti += 1;
                } else if item["src"].is_string() && mode != "text" {
                    if let Some(style) = media.get(mi) {
                        ensure!(
                            item["locked"] != true,
                            "Template would change a locked media item"
                        );
                        count_visual(style, &mut total)?;
                        copy_keys(item, style, BOX);
                        affected += 1;
                    }
                    mi += 1;
                }
            }
            if mode != "text" {
                for decoration in media.iter().skip(mi) {
                    let path = Path::new(string(&decoration["src"]));
                    ensure!(local_file(path), "Network image references are disabled");
                    count_visual(decoration, &mut total)?;
                    let mut visual = capture(decoration);
                    visual["fromTemplate"] = json!(true);
                    to.push(visual);
                    affected += 1;
                }
                if let Some(bg) = settings["backgroundColor"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                {
                    target["settings"]["color"] = json!(bg);
                    affected += 1;
                }
            }
            if slide.is_some() {
                target["settings"]["template"] = template["id"].clone();
            }
        }
        ensure!(affected > 0, "No compatible items on the selected slides");
        if slide.is_none() {
            result.data["settings"]["template"] = template["id"].clone();
        }
        result.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
        result.compile()?;
        Ok(result)
    }
}

fn image_path(path: &Path) -> bool {
    matches!(
        crate::ext(path).as_str(),
        "jpg" | "jpeg" | "webp" | "gif" | "png"
    )
}
fn count_visual(source: &V, total: &mut usize) -> Result<()> {
    for key in BOX.iter().copied().chain(["src", "type"]) {
        if let Some(v) = source.get(key) {
            *total += v
                .as_str()
                .map_or_else(|| serde_json::to_vec(v).map(|b| b.len()), |s| Ok(s.len()))?;
        }
    }
    ensure!(
        *total <= 64 * 1024 * 1024,
        "Expanded template exceeds 64 MiB"
    );
    Ok(())
}
fn apply_text(target: &mut V, source: &V, mode: &str, total: &mut usize) -> Result<()> {
    if mode != "text" {
        count_visual(source, total)?;
        copy_keys(target, source, BOX);
    }
    if mode == "item" {
        return Ok(());
    }
    let lines = source["lines"].as_array().unwrap();
    for (n, line) in target["lines"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        let Some(example) = lines.get(n).or_else(|| lines.first()) else {
            continue;
        };
        ensure!(line.is_object(), "Invalid slide line");
        if let Some(align) = example["align"].as_str() {
            *total += align.len();
            ensure!(
                *total <= 64 * 1024 * 1024,
                "Expanded template exceeds 64 MiB"
            );
            line["align"] = json!(align);
        }
        let Some(styles) = example["text"].as_array() else {
            continue;
        };
        for (j, run) in line["text"]
            .as_array_mut()
            .context("Invalid text runs")?
            .iter_mut()
            .enumerate()
        {
            let Some(style) = styles
                .get(j)
                .or_else(|| styles.first())
                .and_then(|s| s["style"].as_str())
            else {
                continue;
            };
            ensure!(run.is_object(), "Invalid text run");
            *total += style.len();
            ensure!(
                *total <= 64 * 1024 * 1024,
                "Expanded template exceeds 64 MiB"
            );
            run["style"] = json!(style);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn styled() -> Show {
        let mut s = Show::new("Notes", &[("Main", "Private body"), ("End", "Next")]);
        let item = &mut s.data["slides"][&s.cues[0].id]["items"][0];
        item["style"] = json!("left:12px;top:80px;width:1222px;height:900px;");
        item["align"] = json!("text-align:left;align-items:flex-start;");
        item["lines"][0]["text"][0]["style"] =
            json!("font-size:43px;color:#fef156;font-weight:bold;");
        item["lines"][0]["chords"] = json!([{"pos":1,"key":"A"}]);
        item["actions"] = json!({"fixture":"never export"});
        s.data["slides"][&s.cues[0].id]["notes"] = json!("Operator only");
        s.data["slides"][&s.cues[0].id]["settings"]["color"] = json!("#232323");
        s.compile().unwrap();
        s
    }
    #[test]
    fn capture_and_rename_preserve_styles_without_private_content() {
        let temp = tempfile::tempdir().unwrap();
        let source = styled();
        let mut t = Template::from_slide(&source, &source.cues[0].id, "A template").unwrap();
        t.install(temp.path()).unwrap();
        let original = t.file.clone();
        t.rename("New title").unwrap();
        t.install(temp.path()).unwrap();
        assert_eq!(t.file, original);
        let (all, bad) = Template::catalog(temp.path()).unwrap();
        assert_eq!(bad, 0);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name(), "New title");
        let json = serde_json::to_string(&all[0].raw).unwrap();
        for text in ["Private body", "Operator only", "chords", "never export"] {
            assert!(!json.contains(text));
        }
        let target = Show::new("Other", &[("Title", "One"), ("Body", "Two")]);
        let updated = t.apply(&target, Some(&target.cues[1].id)).unwrap();
        assert_eq!(updated.cues[1].text, "Two");
        assert_eq!(updated.cues[1].bg, "#232323");
        assert_eq!(updated.cues[1].layers[0].size, 43.);
        assert_eq!(updated.cues[1].layers[0].bounds, [12., 80., 1222., 900.]);
        assert_eq!(updated.cues[0].layers[0].size, 92.);
        assert_eq!(
            updated.data["slides"][&target.cues[0].id],
            target.data["slides"][&target.cues[0].id]
        );
    }
    #[test]
    fn imported_template_preserves_unknown_fields_and_applies_without_automation() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("old.fst");
        let raw = json!({"id":"../../bad","name":"Legacy","custom":{"flags":[7]},
            "settings":{"actions":[{"id":"do-not-run"}]},"items":[
            {"lines":[{"text":[{"value":"Example","style":"color:#ee5500;font-size:72px;"}]}],
             "actions":{"fixture":"do-not-copy"},"style":"width:1000px;top:12px;"}]});
        save(&source, &serde_json::to_vec(&raw).unwrap()).unwrap();
        let library = temp.path().join("templates");
        let t = Template::import(&library, &source).unwrap();
        assert!(t.file.as_ref().unwrap().starts_with(&library));
        let dest = temp.path().join("out.fstemplate");
        t.export(&dest, false).unwrap();
        let exported: V = serde_json::from_slice(&fs::read(dest).unwrap()).unwrap();
        assert_eq!(exported["template"], raw);
        let mut s = styled();
        let first = s.cues[0].id.clone();
        s.data["slides"][&first]["items"][0]["lines"][0]["text"]
            .as_array_mut()
            .unwrap()
            .push(json!({"value":" plus","binding":"local"}));
        let repeated = s.order()[0].clone();
        s.order().push(repeated);
        s.compile().unwrap();
        let updated = t.apply(&s, None).unwrap();
        assert_eq!(updated.cues[0].text, "Private body plus");
        assert_eq!(updated.cues[0].notes, "Operator only");
        assert_eq!(updated.cues[0].text, updated.cues[2].text);
        assert_eq!(updated.cues[1].layers[0].size, 72.);
        assert_eq!(updated.data["layouts"], s.data["layouts"]);
        assert_eq!(updated.data["meta"], s.data["meta"]);
        let item = &updated.data["slides"][&first]["items"][0];
        assert_eq!(item["actions"]["fixture"], "never export");
        assert_eq!(item["lines"][0]["chords"][0]["pos"], 1);
        assert_eq!(item["lines"][0]["text"][1]["binding"], "local");
        assert_eq!(
            item["lines"][0]["text"][1]["style"],
            "color:#ee5500;font-size:72px;"
        );
        s.data["locked"] = json!(true);
        assert!(t.apply(&s, None).is_err());
    }
    #[test]
    fn packed_template_relinks_assets_and_preserves_existing_media() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("templates");
        let image = temp.path().join("art.jpg");
        save(&image, b"\xff\xd8\xffimage").unwrap();
        let t=Template::parse(json!({"template":{"id":"card","name":"Photo","items":[{"type":"media","src":image,"style":"width:245px;"}],"settings":{"backgroundPath":image}}})).unwrap();
        let dest = temp.path().join("pack.fstemplate");
        t.export(&dest, true).unwrap();
        let imported = Template::import(&folder, &dest).unwrap();
        let asset = Path::new(string(&imported.raw["template"]["items"][0]["src"]));
        assert!(asset.starts_with(&folder));
        assert_eq!(fs::read(asset).unwrap(), fs::read(&image).unwrap());
        assert_eq!(
            imported.raw["template"]["settings"]["backgroundPath"],
            json!(asset)
        );
        let mut s = styled();
        s.data["slides"][&s.cues[0].id]["items"]
            .as_array_mut()
            .unwrap()
            .push(json!({"src":"existing.jpg"}));
        s.set_image(&s.cues[0].clone(), Some(Path::new("own.png")));
        s.compile().unwrap();
        let updated = imported.apply(&s, None).unwrap();
        assert_eq!(updated.cues[0].image.as_deref(), Some(Path::new("own.png")));
        assert_eq!(updated.cues[1].image.as_deref(), Some(asset));
        assert_eq!(
            updated.data["slides"][&s.cues[0].id]["items"][1]["src"],
            "existing.jpg"
        );
        assert_eq!(
            updated.data["slides"][&s.cues[1].id]["items"][1]["src"],
            json!(asset)
        );
        let twice = imported.apply(&updated, None).unwrap();
        assert_eq!(updated.data["slides"], twice.data["slides"]);
    }
    #[test]
    fn invalid_input_does_not_change_catalog_or_slide() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("bad.json");
        save(&path, b"{}").unwrap();
        assert!(Template::import(temp.path(), &path).is_err());
        assert!(Template::catalog(temp.path()).unwrap().0.is_empty());
        let s = styled();
        let raw = s.data.clone();
        let t =
            Template::parse(json!({"name":"Test","items":[{"src":"//host/remote.jpg"}]})).unwrap();
        assert!(t.apply(&s, None).is_err());
        assert_eq!(s.data, raw);
    }
}
