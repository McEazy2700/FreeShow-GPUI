//! Test the pixels passed to the actual GPUI cache, using only generated
//! BGRA patterns. No source files, graphics devices or display required.
use super::{Frame, Layer, Raster, RenderImage, RgbaImage};
use serde_json::{Value, json};

fn photo(style: &str, fit: &str, crop: Value) -> Layer {
    Layer::read(
        0,
        &json!({
            "type":"media", "src":"art.png", "style":style, "fit":fit, "cropping":crop
        }),
    )
}

fn numbered(w: u32, h: u32) -> RenderImage {
    RenderImage::new([Frame::new(RgbaImage::from_fn(w, h, |x, y| {
        image::Rgba([(1 + x + w * y) as u8, 0, 0, 255])
    }))])
}

fn key(l: &Layer) -> Raster {
    Raster::new(l, l.rotation.unwrap())
}

fn blue(key: &Raster, source: &RenderImage) -> Vec<u8> {
    let (image, size) = key.render(source).unwrap();
    assert_eq!(key.bytes(), size);
    image
        .as_bytes(0)
        .unwrap()
        .chunks_exact(4)
        .map(|p| p[0])
        .collect()
}

#[test]
fn clipped_quarter_turn_applies_each_edge_before_turning() {
    let style = "width:8px;height:4px;transform:rotate(90deg)";
    let crop = json!({"type":"clip","left":25,"top":"25","right":12.5,"bottom":25});
    let raster = key(&photo(style, "fill", crop));
    assert_eq!(raster.grid(), Some((2, 5)));
    // Rows retained from the 8x4 image are 11..15 and 19..23.
    assert_eq!(
        blue(&raster, &numbered(8, 4)),
        [19, 11, 20, 12, 21, 13, 22, 14, 23, 15]
    );
}

#[test]
fn zoom_and_legacy_crop_keep_frame_and_never_bleed_hidden_columns() {
    let style = "width:8px;height:4px;transform:rotate(-90deg)";
    let zoom = key(&photo(style, "fill", json!({"type":"ppt","left":50})));
    let legacy = key(&photo(style, "fill", json!({"left":50})));
    let clip = key(&photo(style, "fill", json!({"type":"clip","left":50})));
    assert!(zoom == legacy && zoom != clip);
    assert_eq!(zoom.grid(), Some((4, 8)));
    assert_eq!(clip.grid(), Some((4, 4)));
    let mask = RenderImage::new([Frame::new(RgbaImage::from_fn(4, 2, |x, _| {
        image::Rgba([if x < 2 { 255 } else { 10 }, 0, 0, 255])
    }))]);
    assert_eq!(blue(&zoom, &mask), vec![10; 32]);
    assert_eq!(blue(&clip, &mask), vec![10; 16]);
    // Overlapping same-size variants differ by offset, even during a drag.
    let mut other = photo(style, "fill", json!({"type":"clip","right":50}));
    let right = key(&other);
    assert!(right != clip);
    assert_eq!(blue(&right, &mask), vec![255; 16]);
    other.bounds = [200., 200., 80., 40.];
    assert!(key(&other) == right);
}

#[test]
fn contain_and_cover_are_resolved_in_the_expanded_media_box() {
    let src = numbered(4, 4);
    let style = "width:8px;height:4px;rotate:180deg";
    let crop = json!({"type":"clip","left":50});
    let contain = key(&photo(style, "contain", crop.clone()));
    // Centering a square in 8x4 leaves two blank columns on both sides.
    // After trimming the left half and turning 180°, blank columns lead.
    assert_eq!(
        blue(&contain, &src),
        [0, 0, 16, 15, 0, 0, 12, 11, 0, 0, 8, 7, 0, 0, 4, 3]
    );
    let cover = key(&photo(style, "cover", crop.clone()));
    let fitted = blue(&cover, &src);
    assert_eq!(fitted.len(), 16);
    assert!(fitted.iter().all(|byte| *byte > 0));
    assert!(fitted[0] > fitted[15]);
    for mode in ["none", "scale-down"] {
        let layer = photo(style, mode, crop.clone());
        assert_eq!(blue(&key(&layer), &src), blue(&contain, &src));
    }
}

#[test]
fn extreme_zoom_is_bounded_and_rounded_panels_keep_their_mask() {
    let zoom = photo(
        "width:40px;height:40px;rotate:90deg",
        "fill",
        json!({"type":"ppt","top":99,"left":99}),
    );
    let src = numbered(4, 4);
    let last = key(&zoom);
    assert_eq!(last.bytes(), 6400);
    assert_eq!(blue(&last, &src), vec![16; 1600]);
    let layer = photo(
        "width:80px;height:40px;padding:2px;border-radius:12px;rotate:45deg",
        "fill",
        json!({"type":"clip","left":50}),
    );
    let raster = key(&layer);
    assert_eq!(raster.grid(), Some((57, 57)));
    let output = raster.render(&src).unwrap().0;
    let alpha = |x: usize, y: usize| output.as_bytes(0).unwrap()[(y * 57 + x) * 4 + 3];
    assert_eq!(alpha(28, 28), 255);
    assert_eq!(alpha(0, 0), 0);
    assert_eq!(alpha(28, 4), 0);
    assert_eq!(alpha(28, 12), 255);
}
