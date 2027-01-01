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
        ("fromTime", json!(-12)),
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

#[test]
fn trim_is_part_of_review_and_duplicate_video_identity() {
    let mut a = item(8);
    a["fromTime"] = json!(0.2);
    a["toTime"] = json!(0.8);
    let mut b = a.clone();
    b["fromTime"] = json!("0.2");
    let mut s = show(vec![a.clone(), b.clone()]);
    let mut screen = Screen::default();
    screen.take(&s, 0);
    let mut deck = Deck::default();
    let initial = Review::capture(&screen).unwrap();
    assert_eq!(initial.paths.len(), 1);
    assert!(initial.paths[0].clip.is_some());
    deck.review = Some(initial);
    b["toTime"] = json!(0.81);
    assert!(sources(&show(vec![a, b.clone()]).cues[0]).is_err());
    let id = s.cues[0].id.clone();
    s.data["slides"][&id]["items"] = json!([b]);
    s.compile().unwrap();
    screen.take(&s, 0);
    deck.reconcile(&mut screen, false, true).unwrap();
    assert!(deck.review.is_none() && deck.playing.is_empty());
}

#[test]
#[ignore = "requires native H.264 decoding and the silent motion.mp4 fixture"]
fn native_trim_transport() -> anyhow::Result<()> {
    use super::{Permit, Playing};
    use anyhow::{Context, ensure};
    use std::time::{Duration, Instant};
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/motion.mp4");
    for repeat in [true, false] {
        let (start, end) = if repeat { (0.67, 1.24) } else { (0.07, 0.29) };
        let source = Source::read(&json!({
            "src":path,"type":"media","mediaType":"file",
            "fromTime":start,"toTime":end,"loop":repeat
        }))
        .context("Unknown video item")?;
        let p = Playing::open(&Permit {
            source,
            stamp: Stamp::inspect(&path)?,
        })?;
        let mut trim = p.trim.context("Trim not recognized")?;
        let deadline = Instant::now() + Duration::from_secs(25);
        let mut previous = 0;
        let mut wraps = 0;
        let mut rendered = 0;
        let mut restarted = false;
        loop {
            let output = trim.poll(&p.decoder, &p.source)?;
            let status = p.decoder.0.status();
            ensure!(status.muted, "Trim lost mute");
            ensure!(
                Instant::now() < deadline,
                "Trim timeout, repeat {repeat}, status {status:?}"
            );
            if let Some(pic) = output {
                let pixels = pic.as_bytes(0).context("No pixels")?;
                ensure!(
                    pixels.len() == 160 * 90 * 4,
                    "Unexpected fixture dimensions"
                );
                // The fixture's red patch at (139,52) turns cyan at 0.5s.
                // Check every displayed picture, including loop/restart seeks.
                let mut red = 0u32;
                let mut green = 0u32;
                for y in 49..=55 {
                    for x in 136..=142 {
                        let i = (160 * y + x) * 4;
                        red += u32::from(pixels[i + 2]);
                        green += u32::from(pixels[i + 1]);
                    }
                }
                let ok = if repeat {
                    green > 185 * 49 && red < 75 * 49
                } else {
                    red > 128 * 49 && green < 120 * 49
                };
                ensure!(
                    ok,
                    "Wrong trim pixels at {} ms, red {}, green {}",
                    status.position_ms,
                    red / 49,
                    green / 49
                );
                if previous > status.position_ms + 150 {
                    wraps += 1;
                }
                previous = status.position_ms;
                rendered += 1;
            }
            if repeat && wraps >= 2 && rendered >= 5 {
                break;
            }
            if !repeat && trim.done() {
                ensure!(rendered > 0, "No trimmed frames before stop");
                std::thread::sleep(Duration::from_millis(160));
                ensure!(
                    trim.poll(&p.decoder, &p.source)?.is_none() && p.decoder.0.status().paused,
                    "Trim did not hold its last frame"
                );
                if restarted {
                    break;
                }
                trim.restart(&p.decoder)?;
                restarted = true;
                rendered = 0;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        println!(
            "Trim {start}–{end}s verified, repeat={repeat}, wraps={wraps}, restart={restarted}"
        );
    }
    Ok(())
}
