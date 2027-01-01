use super::{Arc, STANDARD, Show, V, json, prepare, validate};
use base64::Engine;
use image::{ImageDecoder, ImageReader, Rgba, RgbaImage};
use std::{fs, path::Path};

fn slide(items: V) -> Arc<Show> {
    let mut show = Show::new("Synthetic", &[]);
    let id = show.cues[0].id.clone();
    let data = &mut show.data["slides"][&id];
    data["settings"]["color"] = json!("#000000");
    data["items"] = items;
    show.compile().unwrap();
    Arc::new(show)
}

fn item(path: &Path) -> V {
    json!({"src":path,"type":"media","fit":"fill","cropping":{"type":"clip","left":50},
           "style":"left:500px;top:220px;width:400px;height:200px;transform-origin:top left;rotate:90deg;"})
}

#[test]
fn png_and_reviewed_thumbnail_exclude_all_hidden_columns() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("palette.png");
    // Exceed preview width so a downsample-before-crop implementation
    // loses the boundary. Use an exact half at an odd column.
    let palette = RgbaImage::from_fn(2062, 40, |x, y| {
        Rgba(if x < 1031 {
            [255, 0, 255, 255]
        } else if y < 20 {
            [0, 255, 0, 255]
        } else {
            [255, 255, 0, 255]
        })
    });
    let original = crate::raster::png(&palette).unwrap();
    fs::write(&source, &original).unwrap();
    let clip = item(&source);
    let mut zoom = clip.clone();
    zoom["style"] = json!("left:700px;top:220px;width:400px;height:200px;");
    zoom["cropping"]["type"] = json!("ppt");
    let mut legacy = zoom.clone();
    legacy["style"] = json!("left:1200px;top:220px;width:400px;height:200px;rotate:180deg;");
    legacy["cropping"] = json!({"left":"50"});
    let show = slide(json!([clip, zoom, legacy]));
    let still = prepare(show.clone(), 0).unwrap();
    let png = image::load_from_memory(&still.png).unwrap().to_rgb8();
    let jpeg = STANDARD
        .decode(
            still
                .jpeg
                .as_ref()
                .unwrap()
                .strip_prefix("data:image/jpeg;base64,")
                .unwrap(),
        )
        .unwrap();
    let small = image::load_from_memory(&jpeg).unwrap().to_rgb8();
    for (x, y, expected) in [
        (400, 320, [0, 0, 0]),
        (450, 510, [0, 255, 0]),
        (350, 510, [255, 255, 0]),
        (650, 320, [0, 0, 0]),
        (760, 260, [0, 255, 0]),
        (1060, 360, [255, 255, 0]),
        (1260, 260, [255, 255, 0]),
        (1550, 360, [0, 255, 0]),
    ] {
        assert_eq!(png.get_pixel(x, y).0, expected, "PNG at {x},{y}");
        let actual = small.get_pixel(x / 2, y / 2).0;
        assert!(
            actual.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) < 8),
            "{actual:?}"
        );
    }
    // Blue is reserved exclusively for the hidden half. Even the enlarged
    // edge pixels must stay free of that channel.
    assert!(png.pixels().all(|pixel| pixel[2] == 0));
    assert_eq!(fs::read(source).unwrap(), original);
    assert_eq!(show.cues[0].layers[0].bounds, [500., 220., 400., 200.]);
}

#[test]
fn contain_uses_uncut_fit_and_preserves_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("alpha.png");
    let source = RgbaImage::from_fn(64, 64, |x, _| {
        Rgba(if x < 32 {
            [255, 0, 255, 255]
        } else {
            [0, 255, 0, 128]
        })
    });
    fs::write(&path, crate::raster::png(&source).unwrap()).unwrap();
    let mut i = item(&path);
    i["style"] = json!("left:100px;top:100px;width:200px;height:100px;");
    i["fit"] = json!("contain");
    let show = slide(json!([i]));
    let png = super::super::render::draw(&show.cues[0]).unwrap();
    assert_eq!(png.get_pixel(170, 150).0, [0, 0, 0, 255]);
    assert_eq!(png.get_pixel(220, 150).0, [0, 128, 0, 255]);
    assert_eq!(png.get_pixel(270, 150).0, [0, 0, 0, 255]);
}

#[test]
fn jpeg_crop_uses_stored_pixel_coordinates_before_exif() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raw.jpg");
    let src = RgbaImage::from_fn(128, 64, |x, _| {
        Rgba(if x < 64 {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 255]
        })
    });
    let mut jpeg = crate::raster::jpeg(&src, 96).unwrap();
    // Single little-endian EXIF orientation tag, quarter-turn clockwise.
    jpeg.splice(
        2..2,
        [
            255, 225, 0, 34, b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 18,
            1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        ],
    );
    fs::write(&path, jpeg).unwrap();
    let mut decoder = ImageReader::open(&path).unwrap().into_decoder().unwrap();
    assert_eq!(
        decoder.orientation().unwrap(),
        image::metadata::Orientation::Rotate90
    );
    let show = slide(json!([item(&path)]));
    let still = prepare(show, 0).unwrap();
    let png = image::load_from_memory(&still.png).unwrap().to_rgb8();
    for y in [450, 590] {
        for x in [330, 470] {
            let p = png.get_pixel(x, y);
            assert!(p[1] > 240 && p[0] < 12 && p[2] < 12, "{x},{y}: {p:?}");
        }
    }
}

#[test]
fn malformed_dynamic_and_effect_crops_never_fall_back_to_full_picture() {
    let good = item(Path::new("sample.png"));
    assert!(validate(&slide(json!([good])), 0).is_ok());
    for (k, value) in [
        ("cropping", json!({"type":"bad","left":25})),
        ("cropping", json!({"left":65,"right":35})),
        ("style", json!("transform:rotate(20deg) scale(1.2)")),
        ("style", json!("rotate:30deg;rotate:80deg;")),
        ("style", json!("clip-path:circle(50%)")),
        ("fit", json!("blur")),
        ("flipped", json!(true)),
        ("filter", json!("invert(1)")),
        ("src", json!("animation.gif")),
        ("src", json!("animation.webp")),
        ("src", json!("//example.invalid/hidden.png")),
        ("private", json!(true)),
    ] {
        let mut bad = good.clone();
        bad[k] = value;
        let show = slide(json!([bad]));
        assert!(validate(&show, 0).is_err(), "{k}");
        assert!(prepare(show, 0).is_err());
    }
    let mut hidden = good.clone();
    hidden["hidden"] = json!(true);
    hidden["cropping"] = json!({"left":400});
    assert!(validate(&slide(json!([good, hidden])), 0).is_ok());
}

#[test]
fn invalid_or_excessive_files_never_produce_a_preview() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("art.png");
    let show = slide(json!([item(&path)]));
    fs::write(&path, b"not a picture").unwrap();
    assert!(prepare(show.clone(), 0).is_err());
    fs::File::create(&path)
        .unwrap()
        .set_len(49 * 1024 * 1024)
        .unwrap();
    assert!(prepare(show, 0).is_err());
}

#[test]
fn repeated_crop_detects_source_change_before_reusing_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("changed.png");
    let photo = RgbaImage::from_pixel(8, 8, Rgba([40, 80, 120, 255]));
    fs::write(&path, crate::raster::png(&photo).unwrap()).unwrap();
    let show = slide(json!([item(&path)]));
    let layer = &show.cues[0].layers[0];
    let mut cache = super::super::crop::Source::default();
    let (first, _) = cache.picture(layer, &path).unwrap();
    assert_eq!(first.get_pixel(70, 70).0, [40, 80, 120, 255]);
    fs::write(&path, b"changed").unwrap();
    let message = cache.picture(layer, &path).unwrap_err().to_string();
    assert!(message.contains("changed during export"), "{message}");
}
