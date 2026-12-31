use super::*;
use crate::{Layer, Show, json};

#[test]
fn camera_files_keep_identifiers_without_exposing_device_metadata_or_file_sources() {
    let mut show = Show::new("Imported", &[("Intro", "")]);
    let id = show.cues[0].id.clone();
    let raw = json!([
        {"type":"camera","device":{"id":"legacy"},"style":"left:5%;top:200px;width:25%;height:300px;"},
        {"type":"media","mediaType":"input","device":{"type":"camera","id":"never-open","name":"test camera"},
         "lines":[{"text":[{"value":"private caption"}]}],"src":"unrelated.jpg","fit":"fill","future":[42]},
        {"type":"camera","hidden":true},
        {"type":"media","mediaType":"input","device":{"type":"screen"},"src":"unrelated.jpg"}
    ]);
    show.data["slides"][&id]["items"] = raw.clone();
    show.compile().unwrap();
    let cue = &show.cues[0];
    assert!(cue.text.is_empty());
    assert_eq!(cue.layers.len(), 2);
    assert_eq!(cue.layers[0].bounds, [96., 200., 480., 300.]);
    assert!(
        cue.layers
            .iter()
            .all(|l| l.camera.is_some() && !l.editable && l.image.is_none())
    );
    let parsed = Show::parse(std::str::from_utf8(&show.export().unwrap()).unwrap()).unwrap();
    assert_eq!(parsed.data["slides"][&id]["items"], raw);
}

#[test]
fn never_substitute_a_physical_camera_for_another_input() {
    for kind in [
        "window",
        "screen",
        "omt",
        "ndi",
        "blackmagic",
        "vdo",
        "future",
        "",
    ] {
        for t in ["camera", "media"] {
            let raw = json!({"type":t,"mediaType":"input","device":{"type":kind},"src":"test.png","lines":[]});
            let l = Layer::read(0, &raw);
            assert!(l.camera.is_none() && l.image.is_none() && !l.editable);
        }
    }
    assert!(Plate::read(&json!({"type":"media","mediaType":"input"})).is_none());
    assert!(Plate::read(&json!({"type":"media","device":{"type":"camera"}})).is_none());
}

#[test]
fn clip_and_ppt_preserve_bounds_and_bad_crops_hide_the_feed() {
    let shape = |crop: V| Plate::geometry(&json!({"type":"camera","cropping":crop}));
    assert_eq!(
        shape(json!({"left":25,"top":"50","type":"clip"})),
        Some(Plate::Crop {
            rect: [0.25, 0.5, 0.75, 0.5],
            clip: true
        })
    );
    assert_eq!(
        shape(json!({"right":50,"bottom":25})),
        Some(Plate::Crop {
            rect: [0., 0., 0.5, 0.75],
            clip: false
        })
    );
    for crop in [
        json!({"left":"NaN"}),
        json!({"top":-2}),
        json!({"right":80,"left":20}),
        json!({"type":"unknown"}),
        json!(true),
    ] {
        assert_eq!(shape(crop), None);
    }
    let blocked = Plate::read(&json!({"type":"camera","filter":"blur(10px)"}));
    assert_eq!(blocked.as_deref(), Some(&Plate::Unavailable));
}

#[test]
fn editor_respects_locks_and_metadata_and_does_not_bind_a_device() {
    use Action::*;
    let mut items = vec![json!({"type":"media","mediaType":"input","device":{"type":"screen"}})];
    write(&mut items, Add).unwrap();
    assert_eq!(items[1]["device"]["id"], "");
    items[1]["device"]["id"] = json!("historical-id");
    items[1]["style"] = json!("opacity:0.5;left:0;");
    write(&mut items, Place(1, "Lower right")).unwrap();
    write(&mut items, Fit(1, "cover")).unwrap();
    assert_eq!(Layer::read(1, &items[1]).bounds, [1216., 656., 640., 360.]);
    assert!(string(&items[1]["style"]).contains("opacity:0.5;"));
    assert_eq!(items[1]["device"]["id"], "historical-id");
    items[1]["readOnly"] = json!(true);
    let before = items.clone();
    for op in [
        Remove(0),
        Remove(1),
        Fit(1, "fill"),
        Place(1, "Center"),
        Remove(2),
    ] {
        assert!(write(&mut items, op).is_err());
        assert_eq!(items, before);
    }
    items[1]["readOnly"] = json!(false);
    write(&mut items, Remove(1)).unwrap();
    assert_eq!(items, [before[0].clone()]);
}
