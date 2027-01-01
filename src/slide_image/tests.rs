mod crops;
use super::*;
use serde_json::json;

fn fixture() -> Show {
    let mut show = Show::new("Demo", &[("Intro", "TEST"), ("End", "End")]);
    let id = show.cues[0].id.clone();
    show.data["slides"][&id]["notes"] = json!("Never print this");
    show.data["slides"][&id]["items"][0]["style"] = json!(
        "left:460px;top:380px;width:700px;height:300px;background-color:#ff0000;transform:rotate(90deg);"
    );
    show.compile().unwrap();
    show
}
#[test]
fn private_and_disabled_blocks_never_reach_renderer() {
    let mut show = fixture();
    let id = show.cues[0].id.clone();
    show.data["slides"][&id]["items"][0]["private"] = json!(true);
    assert!(validate(&show, 0).is_err());
    assert!(validate(&show, 2).is_err());
    assert!(validate(&show, 1).is_ok());
    Arc::make_mut(&mut show.cues[1]).disabled = true;
    assert!(validate(&show, 1).is_err());
}
#[test]
fn native_png_rotation_glyphs_and_thumbnail_roundtrip() {
    let show = Arc::new(fixture());
    let frame = prepare(show, 0).unwrap();
    let png = image::load_from_memory(&frame.png).unwrap().into_rgb8();
    assert_eq!(png.dimensions(), (1920, 1080));
    assert_eq!(png.get_pixel(800, 220).0, [255, 0, 0]);
    assert_ne!(png.get_pixel(500, 530).0, [255, 0, 0]);
    assert!(
        image::imageops::crop_imm(&png, 700, 330, 220, 400)
            .to_image()
            .pixels()
            .filter(|p| p.0 == [255; 3])
            .count()
            > 200
    );
    let data = STANDARD
        .decode(
            frame
                .jpeg
                .unwrap()
                .strip_prefix("data:image/jpeg;base64,")
                .unwrap(),
        )
        .unwrap();
    assert_eq!(
        image::load_from_memory(&data)
            .unwrap()
            .to_rgb8()
            .dimensions(),
        (960, 540)
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test");
    save(path.clone(), &frame.png).unwrap();
    assert!(save(path.clone(), b"no").is_err());
    assert!(save(path.with_extension("show"), b"no").is_err());
    assert_eq!(
        std::fs::read(path.with_extension("png")).unwrap(),
        &*frame.png
    );
}
#[test]
fn exact_reviewed_revision_layout_and_occurrence_only() {
    let show = Arc::new(fixture());
    let before = Instant::now() - std::time::Duration::from_secs(1);
    let now = Instant::now();
    let grant = Grant {
        show: Arc::downgrade(&show),
        index: 1,
        jpeg: "reviewed".into(),
        since: now,
    };
    let data = json!({"showId":show.key,"layoutId":show.layout(),"index":1});
    let live = Some((show.key.as_str(), 1, show.layout()));
    assert_eq!(grant.query(&data, &show, None, now).unwrap(), "reviewed");
    assert!(grant.query(&json!({}), &show, live, now).is_ok());
    assert!(grant.query(&data, &show, None, before).is_err());
    assert!(
        grant
            .query(&data, &Arc::new((*show).clone()), None, now)
            .is_err()
    );
    for invalid in [
        json!({"index":0}),
        json!({"index":"1"}),
        json!({"layoutId":null}),
        json!({"showId":"other"}),
    ] {
        assert!(grant.query(&invalid, &show, live, now).is_err());
    }
}
