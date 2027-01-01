use super::{Deck, Frame, Frames, Review, Source, Stamp, sources};
use crate::{Screen, Show, V, crop};
use serde_json::json;
use std::{path::PathBuf, sync::Arc};

fn file(n: usize) -> PathBuf {
    std::env::temp_dir().join(format!("slide-video-{n}.mp4"))
}
fn item(n: usize) -> V {
    json!({"type":"media","mediaType":"file","src":file(n),"style":"left:20%;top:25%;width:40%;height:50%","loop":false})
}
fn show(items: Vec<V>) -> Show {
    let mut s = Show::new("Item video", &[("First", "One"), ("Second", "Two")]);
    let id = s.cues[0].id.clone();
    s.data["slides"][&id]["items"] = json!(items);
    s.compile().unwrap();
    s
}

#[test]
fn duplicate_boxes_share_one_source_and_review_does_not_open_files() {
    let mut clipped = item(0);
    clipped["cropping"] = json!({"type":"clip","left":50});
    let s = show(vec![item(0), clipped, item(1)]);
    let cue = &s.cues[0];
    assert_eq!(cue.layers.len(), 3);
    assert_eq!(cue.layers[0].bounds, [384., 270., 768., 540.]);
    assert!(!cue.layers[0].editable);
    assert_eq!(
        cue.layers[1]
            .crop
            .as_ref()
            .unwrap()
            .bounds(cue.layers[1].bounds),
        Some([768., 270., 384., 540.])
    );
    let mut d = Deck::default();
    let mut screen = Screen::default();
    screen.take(&s, 0);
    let review = Review::capture(&screen).unwrap();
    assert_eq!(review.paths.len(), 2);
    assert!(!review.paths[0].repeat);
    d.reconcile(&mut screen, false, true).unwrap();
    assert!(d.playing.is_empty() && !d.running() && d.permits.is_empty());
    d.review = Some(review);
    d.reconcile(&mut screen, true, true).unwrap();
    assert!(d.review.is_none());
    screen.hide_bg = true;
    assert!(Review::capture(&screen).is_err());
}

#[test]
fn refuses_unknown_devices_external_urls_unsafe_crops_and_too_many_movies() {
    for path in [
        "https://example.invalid/v.mp4",
        "file:///tmp/a.mp4",
        r"\\server\remote\a.mp4",
        "//host/movie.mp4",
        "../a.mp4",
        "x.mp4",
    ] {
        assert!(Source::read(&json!({"type":"media","src":path})).is_none());
    }
    assert!(Source::read(&json!({"type":"media","mediaType":"input","src":file(0)})).is_none());
    assert!(sources(&show(vec![item(0), item(1), item(2)]).cues[0]).is_err());
    for (field, value) in [
        ("cropping", json!({"left":100})),
        ("fromTime", json!(12)),
        ("filter", json!("incompatible()")),
        ("speed", json!(2)),
        ("flipped", json!(true)),
    ] {
        let mut v = item(0);
        v[field] = value;
        assert!(sources(&show(vec![v]).cues[0]).is_err(), "{field}");
    }
    let mut repeated = item(0);
    repeated["loop"] = json!(true);
    assert!(sources(&show(vec![item(0), repeated]).cues[0]).is_err());
}

#[test]
fn crop_editor_creates_video_and_preserves_unknown_metadata() {
    let mut s = show(vec![]);
    let cue = s.cues[0].clone();
    crop::edit(&mut s, &cue, crop::Action::Add(file(0))).unwrap();
    s.data["slides"][&cue.id]["items"][0]["custom"] = json!("kept");
    crop::edit(&mut s, &cue, crop::Action::Step(0, 0, 25)).unwrap();
    crop::edit(&mut s, &cue, crop::Action::Fit(0, "cover")).unwrap();
    crop::edit(&mut s, &cue, crop::Action::LoopVideo(0, false)).unwrap();
    s.compile().unwrap();
    let it = &s.data["slides"][&cue.id]["items"][0];
    assert_eq!(it["mediaType"], "file");
    assert_eq!(it["custom"], "kept");
    assert_eq!(it["fit"], "cover");
    assert_eq!(it["loop"], false);
    assert!(s.cues[0].layers[0].video.is_some());
    assert!(s.cues[0].layers[0].crop.is_some());
    crop::edit(&mut s, &cue, crop::Action::Remove(0)).unwrap();
    assert_eq!(s.data["slides"][&cue.id]["items"], json!([]));
}

#[test]
fn transition_holds_departing_image_only_until_it_is_cleared() {
    let s = show(vec![item(0)]);
    let mut screen = Screen::default();
    screen.take(&s, 0);
    let source = sources(&s.cues[0]).unwrap().remove(0);
    let picture = Arc::new(gpui::RenderImage::new([image::Frame::new(
        image::RgbaImage::new(2, 2),
    )]));
    screen.video_items = Frames(Some(Arc::new(vec![Frame {
        source: source.clone(),
        picture: picture.clone(),
    }])));
    screen.take(&s, 1);
    assert!(screen.video_items.get(&source).is_none());
    assert!(Arc::ptr_eq(
        screen.old_video_items.get(&source).unwrap(),
        &picture
    ));
    Deck::default().stop(&mut screen);
    assert!(screen.old_video_items.get(&source).is_none());
}

#[test]
fn file_checks_reject_disguised_playlists_and_recheck_changes() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("video.mp4");
    std::fs::write(&path, b"#EXTM3U\nhttps://example.invalid/video\n").unwrap();
    assert!(Stamp::inspect(&path).is_err());
    std::fs::write(&path, b"1234ftypisom1234").unwrap();
    let stamp = Stamp::inspect(&path).unwrap();
    std::fs::write(&path, b"1234ftypisom1234567").unwrap();
    assert!(Stamp::inspect(&path).unwrap() != stamp);
    #[cfg(unix)]
    {
        let link = temp.path().join("alias.mp4");
        std::os::unix::fs::symlink(path, &link).unwrap();
        assert!(Stamp::inspect(&link).is_err());
    }
}
