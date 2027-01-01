//! A local, bounded FreeShow Effects dictionary. The only rendered data is
//! numeric, a fixed list of flags, and parsed colors. No asset lookups.
use super::*;
use std::{io::Read, path::Path, sync::LazyLock};
pub(super) const MAX_LAYERS: usize = 24;
const LIMIT: usize = 2 * 1024 * 1024;
const DOC_LIMIT: usize = 64 * 1024;

pub(super) type Book = BTreeMap<String, V>;
pub(super) static ITEMS: LazyLock<Book> = LazyLock::new(|| {
    serde_json::from_str(include_str!("items.json")).expect("FreeShow effect item defaults")
});

pub(super) fn parse_color(s: &str) -> Result<(u32, f32)> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        ensure!(
            matches!(h.len(), 3 | 4 | 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit()),
            "Use #RRGGBB or #RRGGBBAA"
        );
        let hex = if h.len() < 5 {
            h.chars().flat_map(|c| [c, c]).collect::<String>()
        } else {
            h.to_owned()
        };
        let v = u32::from_str_radix(&hex, 16)?;
        return Ok(if hex.len() == 8 {
            (v >> 8, (v & 255) as f32 / 255.)
        } else {
            (v, 1.)
        });
    }
    let parts = s
        .strip_prefix("rgb(")
        .or_else(|| s.strip_prefix("rgba("))
        .and_then(|s| s.strip_suffix(')'))
        .context("Use a hex or RGB color")?;
    let parts = parts
        .split([',', '/', ' '])
        .filter(|s| !s.is_empty())
        .map(str::parse::<f32>)
        .collect::<Result<Vec<_>, _>>()?;
    ensure!(
        (3..=4).contains(&parts.len()) && parts[..3].iter().all(|v| (0.0..=255.).contains(v)),
        "Invalid RGB channels"
    );
    let alpha = parts.get(3).copied().unwrap_or(1.);
    ensure!((0.0..=1.).contains(&alpha), "Invalid alpha");
    Ok((
        (parts[0] as u32) << 16 | (parts[1] as u32) << 8 | parts[2] as u32,
        alpha,
    ))
}
pub(super) fn background(s: &str) -> Result<Option<(u32, u32)>> {
    let s = s.trim();
    if s.is_empty() || s == "transparent" {
        return Ok(None);
    }
    let solid = |s: &str| -> Result<u32> {
        let (rgb, a) = parse_color(s)?;
        ensure!(a == 1., "Choose an opaque background or leave it clear");
        Ok(rgb)
    };
    if let Some(stops) = s
        .strip_prefix("linear-gradient(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let (a, b) = stops
            .split_once(',')
            .context("Choose two hex colors for a gradient")?;
        Ok(Some((solid(a)?, solid(b)?)))
    } else {
        let c = solid(s)?;
        Ok(Some((c, c)))
    }
}
pub(super) fn new_item(kind: &str) -> Result<V> {
    let mut item = ITEMS.get(kind).context("Unsupported effect layer")?.clone();
    item["type"] = json!(kind);
    if kind == "cycle" {
        let stops = [0.18, 0.25, 0.3, 0.7, 0.8, 0.88];
        let colors = item["colors"].as_array().unwrap();
        item["phases"] = V::Array(
            stops
                .iter()
                .zip(colors)
                .map(|(stop, color)| json!({"stop":stop,"color":color}))
                .collect(),
        );
    }
    Ok(item)
}

/// FreeShow places mesh gradients inside a design-pixel inset. Drawing the
/// lattice directly into this rectangle also bounds the number of paint calls.
pub(super) fn mesh_rect(v: &V) -> Result<Option<[f32; 4]>> {
    let crop = &v["cropped"];
    if v["type"] != "mesh_gradient" || crop.is_null() {
        return Ok(None);
    }
    ensure!(crop.is_object(), "Invalid gradient crop");
    let inset = |k: &str, extent: f32| -> Result<f32> {
        let Some(n) = crop.get(k) else { return Ok(0.) };
        let n = n.as_f64().context("Use pixel insets for a gradient")? as f32;
        ensure!((0.0..extent).contains(&n), "Invalid gradient inset");
        Ok(n)
    };
    let x0 = inset("left", 1920.)?;
    let y0 = inset("top", 1080.)?;
    let x1 = 1920. - inset("right", 1920.)?;
    let y1 = 1080. - inset("bottom", 1080.)?;
    ensure!(x1 - x0 >= 1. && y1 - y0 >= 1., "Gradient crop is empty");
    Ok(Some([x0, y0, x1, y1]))
}

pub(super) fn palette_stops(colors: &V) -> Result<V> {
    let list = colors.as_array().context("Choose a color palette")?;
    ensure!((2..=64).contains(&list.len()), "Choose 2 to 64 colors");
    let last = (list.len() - 1) as f64;
    Ok(V::Array(
        list.iter()
            .enumerate()
            .map(|(i, color)| json!({"stop":i as f64/last,"color":color}))
            .collect(),
    ))
}

fn validate_number(k: &str, n: f64) -> Result<()> {
    let (lo, hi, integer) = match k {
        "count" => (1., 1500., true),
        "armCount" | "bandCount" | "flareDiscNum" | "blobCount" | "numRays" | "rayCount" => {
            (1., 64., true)
        }
        "density" => (2., 10., true),
        "x" | "y" | "opacity" | "offset" | "swirlStrength" | "grain" | "motion"
        | "flickerSpeed" => (0., 1., false),
        "speed" | "rotationSpeed" | "pulseSpeed" | "swaySpeed" => (-100., 100., false),
        "angle" => (-360., 360., false),
        "wavelength" => (1., 10000., false),
        "radius" | "width" | "height" | "length" | "baseWidth" | "bandWidth" => (0.1, 4000., false),
        "swayAmplitude" => (0., 10., false),
        "drift" => (0., 100., false),
        _ => (0., 500., false),
    };
    ensure!(
        (lo..=hi).contains(&n) && (!integer || n.fract() == 0.),
        "Check {k} ({lo}–{hi})"
    );
    Ok(())
}
pub(super) fn layer(v: &V) -> Result<V> {
    let name = string(&v["type"]);
    let template = ITEMS
        .get(name)
        .with_context(|| format!("Unsupported effect layer {name:.40}"))?;
    let mut item = v.clone();
    ensure!(
        v.get("hidden").is_none_or(V::is_boolean),
        "Invalid visibility"
    );
    for (key, default) in template.as_object().unwrap() {
        if item[key].is_null() {
            item[key] = default.clone()
        }
        let input = &item[key];
        if default.is_number() {
            validate_number(
                key,
                input
                    .as_f64()
                    .with_context(|| format!("Expected a number for {key}"))?,
            )?;
        } else if default.is_boolean() {
            ensure!(input.is_boolean(), "Invalid {key} flag");
        } else if default.is_array() {
            let colors = input.as_array().context("Invalid color list")?;
            ensure!((2..=64).contains(&colors.len()), "Choose 2 to 64 colors");
            for color in colors {
                parse_color(string(color))?;
            }
        } else if key == "side" {
            ensure!(
                matches!(string(input), "left" | "right" | "top" | "bottom"),
                "Choose left, top, right or bottom"
            );
        } else if !(name == "confetti" && input == "") {
            parse_color(string(input))?;
        }
    }
    if name == "cycle" && v.get("phases").is_none() && v.get("colors").is_none() {
        item["phases"] = new_item("cycle")?["phases"].clone();
    }
    if name == "cycle"
        && let Some(phases) = item.get("phases")
    {
        let list = phases.as_array().context("Invalid cycle phases")?;
        ensure!(
            (2..=64).contains(&list.len()),
            "Choose 2 to 64 cycle phases"
        );
        let mut prev = -1.;
        for phase in list {
            let stop = phase["stop"].as_f64().context("Invalid phase stop")?;
            ensure!(
                (0.0..=1.).contains(&stop) && stop > prev,
                "Cycle stops should increase from zero to one"
            );
            parse_color(string(&phase["color"]))?;
            prev = stop;
        }
        item["colors"] = V::Array(list.iter().map(|p| p["color"].clone()).collect());
    }
    Ok(item)
}
pub(super) fn work(layer: &LayerSpec) -> usize {
    let n = layer.count as usize;
    match string(&layer.item["type"]) {
        "mesh_gradient" => 1920,
        "stars" | "galaxy" | "rain" | "snow" | "grass" | "confetti" => n,
        "fireworks" => 3 * n,
        "city" => n * 30,
        "fog" | "bubbles" => 4 * n,
        "aurora" => layer.item["bandCount"].as_f64().unwrap_or(7.) as usize * 40,
        "rainbow" => 300,
        "bloom" => 512,
        _ => 160,
    }
}
pub(super) fn parse(id: &str, doc: &V) -> Result<Arc<Spec>> {
    ensure!(
        !id.is_empty()
            && id.len() <= 80
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "Invalid effect ID"
    );
    ensure!(
        serde_json::to_vec(doc)?.len() <= DOC_LIMIT,
        "An effect can use up to 64 KiB"
    );
    let name = string(&doc["name"]);
    ensure!(
        !name.trim().is_empty()
            && name.chars().count() <= 80
            && !name.chars().any(char::is_control),
        "Choose an effect name (1–80 characters)"
    );
    ensure!(
        doc.get("bindings")
            .is_none_or(|v| v.is_null() || v.as_array().is_some_and(Vec::is_empty)),
        "Remove output bindings before importing this effect"
    );
    ensure!(
        doc.get("style").is_none_or(|s| s == ""),
        "Custom CSS is unsupported"
    );
    ensure!(
        !doc.get("isDefault").is_some_and(|v| v == true),
        "Make a copy of a built-in effect first"
    );
    for k in [
        "placeUnderSlide",
        "background",
        "displayDuration",
        "opacity",
        "gpuiSpeed",
    ] {
        if let Some(v) = doc.get(k) {
            ensure!(
                match k {
                    "placeUnderSlide" => v.is_boolean(),
                    "background" => v.is_string(),
                    "displayDuration" => v.as_u64().is_some_and(|n| n <= 3600),
                    _ => v.is_number(),
                },
                "Invalid effect {k}"
            );
        }
    }
    let mut doc = doc.clone();
    doc["id"] = json!(id);
    let spec = Spec::parse(&doc)?;
    ensure!(
        spec.defaults.valid(),
        "Use 0–100% opacity, 0–3600 seconds and speed 0.1–4"
    );
    Ok(Arc::new(spec))
}
pub(super) struct Pending {
    pub(super) items: Vec<V>,
    pub(super) skipped: usize,
}
fn imported(mut v: V) -> Result<V> {
    let m = v.as_object_mut().context("Expected a FreeShow effect")?;
    m.remove("isDefault");
    m.remove("id");
    parse("preview", &v)?;
    Ok(v)
}
pub(super) fn import(data: &[u8]) -> Result<Pending> {
    ensure!(data.len() <= LIMIT, "Effect file exceeds 2 MiB");
    let mut v: V = serde_json::from_slice(data)?;
    if v["items"].is_array() {
        return Ok(Pending {
            items: vec![imported(v)?],
            skipped: 0,
        });
    }
    if v["effects"].is_object() && !v["effects"]["items"].is_array() {
        v = v["effects"].take();
    }
    let m = v
        .as_object()
        .context("Choose a FreeShow effect dictionary")?;
    ensure!(
        (1..=128).contains(&m.len()),
        "Choose a dictionary with 1–128 effects"
    );
    let mut items = vec![];
    let mut error = None;
    for item in m.values() {
        match imported(item.clone()) {
            Ok(doc) => items.push(doc),
            Err(e) => error = Some(e),
        }
    }
    if items.is_empty() {
        return Err(error.unwrap());
    }
    items.sort_by_cached_key(|i| string(&i["name"]).to_lowercase());
    Ok(Pending {
        skipped: m.len() - items.len(),
        items,
    })
}
fn file() -> PathBuf {
    home().join("custom-effects.json")
}
pub(super) fn bytes(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        crate::show::local_file(path) && std::fs::symlink_metadata(path)?.is_file(),
        "Choose a local effect file"
    );
    let mut buf = Vec::new();
    std::fs::File::open(path)?
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut buf)?;
    ensure!(buf.len() <= LIMIT, "Effect file exceeds 2 MiB");
    Ok(buf)
}
fn read(path: &Path) -> Result<Book> {
    if !path.try_exists()? {
        return Ok(Book::new());
    }
    Ok(serde_json::from_slice(&bytes(path)?)?)
}
fn compile(book: &Book, builtin: &[Arc<Spec>]) -> Result<Vec<Arc<Spec>>> {
    ensure!(book.len() <= 128, "Save at most 128 custom effects");
    ensure!(
        serde_json::to_vec(book)?.len() <= LIMIT,
        "Custom effects exceed 2 MiB"
    );
    let mut specs = vec![];
    for (id, doc) in book {
        ensure!(
            !builtin.iter().any(|e| e.id == *id),
            "Built-in effects cannot be replaced"
        );
        specs.push(parse(id, doc)?);
    }
    specs.sort_by_cached_key(|s| s.name.to_lowercase());
    Ok(specs)
}
impl Panel {
    pub(super) fn load_custom(&mut self) -> Result<()> {
        let book = read(&file())?;
        let specs = compile(&book, &self.specs[..self.builtin])?;
        self.specs.truncate(self.builtin);
        self.specs.extend(specs);
        self.library = book;
        Ok(())
    }
    pub(super) fn replace(&mut self, book: Book) -> Result<()> {
        self.write_library(&file(), book)
    }
    pub(super) fn write_library(&mut self, path: &Path, book: Book) -> Result<()> {
        ensure!(
            self.library_error.is_none(),
            "Review damaged custom-effects.json before saving"
        );
        let specs = compile(&book, &self.specs[..self.builtin])?;
        ensure!(
            read(path)? == self.library,
            "The effect library changed on disk. Reopen it first."
        );
        save_json(path, &book)?;
        self.specs.truncate(self.builtin);
        self.specs.extend(specs);
        self.library = book;
        Ok(())
    }
    pub(super) fn select(&mut self, index: usize) -> Result<()> {
        let spec = self.specs.get(index).context("Choose an effect")?.clone();
        let params = if index < self.builtin {
            self.custom.get(&spec.id).copied().unwrap_or(spec.defaults)
        } else {
            spec.defaults
        };
        self.audition = Some(Running {
            spec,
            params,
            since: Instant::now(),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Book, ITEMS, background, bytes, compile, import, layer, new_item, parse, parse_color, read,
    };
    use crate::json;

    #[test]
    fn all_twenty_five_layer_defaults_are_valid_and_bounded() {
        assert_eq!(ITEMS.len(), 25);
        for name in ITEMS.keys() {
            let item = new_item(name).unwrap();
            assert_eq!(layer(&item).unwrap(), item);
            let effect = parse("test", &json!({"name":"Rehearsal","items":[item]})).unwrap();
            assert_eq!(effect.layers.len(), 1);
            let l = &effect.layers[0];
            assert!(super::work(l) <= 8000);
            assert!(l.speed.is_finite() && l.x.is_finite() && l.y.is_finite());
        }
    }
    #[test]
    fn free_show_dictionary_preserves_extensions_and_hides_inactive_layers() {
        let data = json!({"id-from-source":{"name":"Blå natt","opacity":0.35,"displayDuration":18,"placeUnderSlide":true,
            "items":[{"type":"wave","side":"right","custom":14},{"type":"spotlight","hidden":true}],
            "extra":{"keep":true}}});
        let v = import(&serde_json::to_vec(&data).unwrap())
            .unwrap()
            .items
            .remove(0);
        assert_eq!(v, data["id-from-source"]);
        let s = parse("fresh", &v).unwrap();
        assert!(s.defaults.under);
        assert_eq!(s.defaults.seconds, 18);
        assert_eq!(s.defaults.alpha, 0.35);
        assert_eq!(s.layers.len(), 1);
        assert_eq!(s.layers[0].item["side"], "right");
        let saved = super::Running {
            params: s.defaults,
            spec: s,
            since: std::time::Instant::now(),
        }
        .document();
        assert_eq!(saved["items"], v["items"]);
        assert_eq!(saved["extra"], v["extra"]);
        assert!(saved.get("id").is_none());
    }
    #[test]
    fn untrusted_metadata_never_opens_an_asset_or_output_target() {
        let bad = [
            json!({"type":"asset","path":"https://example.invalid/image"}),
            json!({"type":"snow","count":100000}),
            json!({"type":"stars","count":0.125}),
            json!({"type":"galaxy","armCount":0}),
            json!({"type":"aurora","colorStops":[]}),
            json!({"type":"wave","side":"northeast"}),
            json!({"type":"cycle","phases":[{"stop":1,"color":"#abc"},{"stop":0,"color":"#000"}]}),
            json!({"type":"triangle","x":"nan"}),
            json!({"type":"mesh_gradient","density":-2}),
            json!({"type":"confetti","loop":"true"}),
            json!({"type":"candle","color":"url(https://example.invalid/candle)"}),
        ];
        for item in bad {
            assert!(layer(&item).is_err(), "{item}");
        }
        for extra in [
            json!({"style":"background:url(file:///x)"}),
            json!({"displayDuration":3601}),
            json!({"opacity":10}),
            json!({"gpuiSpeed":0}),
            json!({"bindings":["other-output"]}),
            json!({"background":"url(file:///x)"}),
        ] {
            let mut data = extra;
            data["name"] = json!("Imported");
            data["items"] = json!([]);
            assert!(parse("test", &data).is_err(), "{data}");
        }
        assert!(parse("../invalid", &json!({"name":"bad","items":[]})).is_err());
        assert!(
            parse(
                "heavy",
                &json!({"name":"bad","items":vec![json!({"type":"fireworks","count":1500});2]})
            )
            .is_err()
        );
        assert!(
            parse(
                "many",
                &json!({"name":"bad","items":vec![json!({"type":"circle"});25]})
            )
            .is_err()
        );
        assert!(import(&vec![b' '; super::LIMIT + 1]).is_err());
    }
    #[test]
    fn rgba_and_two_stop_gradients_are_strict() {
        assert_eq!(parse_color("#abc").unwrap(), (0xaabbcc, 1.));
        assert_eq!(parse_color("#ffaabb80").unwrap(), (0xffaabb, 128. / 255.));
        assert_eq!(
            parse_color("rgba(70,100,200,0.3)").unwrap(),
            (0x4664c8, 0.3)
        );
        assert_eq!(
            background("linear-gradient(#001, #ffbb33)").unwrap(),
            Some((0x11, 0xffbb33))
        );
        assert!(parse_color("rgb(300 0 0)").is_err());
        assert!(parse_color("#ffehi1").is_err());
        assert!(background("rgba(0, 0, 0, 0.4)").is_err());
    }
    #[test]
    fn saved_ids_do_not_shadow_builtins_and_stale_writes_keep_the_previous_library() {
        use super::super::Panel;
        let data = json!({"name":"Trail","items":[{"type":"rain"}]});
        let builtin = parse("rain", &data).unwrap();
        let mut book = Book::new();
        book.insert("rain".into(), data.clone());
        assert!(compile(&book, std::slice::from_ref(&builtin)).is_err());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("effects.json");
        let mut panel = Panel {
            specs: vec![builtin],
            builtin: 1,
            library: Default::default(),
            library_error: None,
            draft: None,
            confirming: None,
            pending: None,
            custom: Default::default(),
            audition: None,
            error: None,
        };
        let book = Book::from([("after".into(), data)]);
        panel.write_library(&file, book.clone()).unwrap();
        assert_eq!(read(&file).unwrap(), book);
        panel.select_key("after").unwrap();
        assert_eq!(panel.audition.as_ref().unwrap().spec.name, "Trail");
        std::fs::write(&file, b"{}").unwrap();
        assert!(panel.write_library(&file, book.clone()).is_err());
        assert_eq!(bytes(&file).unwrap(), b"{}");
        std::fs::write(&file, b"{bad").unwrap();
        assert!(panel.write_library(&file, book).is_err());
        assert_eq!(bytes(&file).unwrap(), b"{bad");
        assert_eq!(panel.specs.len(), 2);
        assert!(bytes(dir.path()).is_err());
    }

    #[test]
    fn choose_only_compatible_effects_from_settings_and_never_import_unrelated_fields() {
        let data = json!({"unrelated":"private","effects":{
            "a":{"name":"Second","items":[{"type":"stars"}]},
            "b":{"name":"First","items":[{"type":"bubbles"}]},
            "c":{"name":"Unsupported","items":[{"type":"asset","path":"file:///private"}]}
        }});
        let pending = import(&serde_json::to_vec(&data).unwrap()).unwrap();
        assert_eq!(pending.skipped, 1);
        assert_eq!(pending.items.len(), 2);
        assert_eq!(pending.items[0]["name"], "First");
        assert_eq!(pending.items[1], data["effects"]["a"]);
        assert!(
            !serde_json::to_string(&pending.items)
                .unwrap()
                .contains("private")
        );
    }

    #[test]
    fn static_background_and_finished_confetti_do_not_request_continuous_redraws() {
        use super::super::Running;
        use std::time::{Duration, Instant};
        let effect = |item| {
            let spec = parse(
                "demo",
                &json!({"name":"Test","background":"#112233","items":[item]}),
            )
            .unwrap();
            Running {
                params: spec.defaults,
                spec,
                since: Instant::now(),
            }
        };
        assert!(!effect(json!({"type":"rectangle"})).animating());
        assert!(!effect(json!({"type":"rainbow"})).animating());
        assert!(!effect(json!({"type":"stars","hidden":true})).animating());
        assert!(effect(json!({"type":"stars"})).animating());
        let mut once = effect(json!({"type":"confetti"}));
        assert!(once.animating());
        once.since -= Duration::from_secs(6);
        assert!(!once.animating());
    }

    #[test]
    fn mesh_crop_uses_design_pixels_and_requires_a_nonempty_viewport() {
        let mesh = |left: f64| json!({"type":"mesh_gradient","cropped":{"left":left,"top":20,"bottom":40,"right":600}});
        assert_eq!(
            super::mesh_rect(&mesh(420.)).unwrap(),
            Some([420., 20., 1320., 1040.])
        );
        assert!(super::mesh_rect(&mesh(1320.)).is_err());
        assert!(super::mesh_rect(&mesh(-1.)).is_err());
        assert!(parse("bad", &json!({"name":"Test","items":[mesh(1321.)]})).is_err());
    }
    #[test]
    fn color_cycle_compiles_free_show_alpha_stops_and_exports_a_revised_palette() {
        let doc = json!({"name":"Sky","items":[{"type":"cycle","phases":[{"stop":0.2,"color":"#00ff0000"},{"stop":0.7,"color":"#018fff"}]}]});
        let spec = parse("sky", &doc).unwrap();
        assert_eq!(
            spec.layers[0].stops,
            [(0.2, (0x00ff00, 0.)), (0.7, (0x018fff, 1.))]
        );
        let native = super::palette_stops(&json!(["#f00", "#0f0", "#00f"])).unwrap();
        assert_eq!(native[1], json!({"stop":0.5,"color":"#0f0"}));
        let default = parse("day", &json!({"name":"Day","items":[{"type":"cycle"}]})).unwrap();
        assert_eq!(default.layers[0].stops.first().unwrap().0, 0.18);
        assert_eq!(default.layers[0].stops.last().unwrap().0, 0.88);
    }
}
