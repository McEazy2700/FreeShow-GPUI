use super::{Clock, Display, Feed, Track, track::validate};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
fn srt_bom_crlf_out_of_order_overlap_offsets_and_backward_seeks() {
    let file = "\u{feff}2\r\n00:00:01,500 --> 00:00:02,500\r\n<b>Second</b>\r\n\r\n1\r\n00:00:00,500 --> 00:00:02,000\r\nFirst\r\n世界\r\n\r\n3\r\n00:00:02,500 --> 00:00:04,000\r\nLast";
    let t = Track::parse(file.as_bytes(), false).unwrap();
    assert_eq!(t.cues.len(), 3);
    assert_eq!(t.cues[0].end, 2000);
    assert!(t.at(499, 0).is_none());
    assert_eq!(t.at(500, 0).as_deref(), Some("First\n世界"));
    assert_eq!(t.at(1500, 0).as_deref(), Some("First\n世界\nSecond"));
    assert_eq!(t.at(2000, 0).as_deref(), Some("Second"));
    assert_eq!(t.at(2500, 0).as_deref(), Some("Last"));
    assert!(t.at(4000, 0).is_none());
    assert!(t.at(500, 100).is_none());
    assert_eq!(t.at(0, -500).as_deref(), Some("First\n世界"));
    assert_eq!(t.at(2600, 100).as_deref(), Some("Last"));
}

#[test]
fn webvtt_ignores_style_notes_cue_placement_and_embedded_timestamp_tags() {
    let file = "WEBVTT sample\n\nSTYLE\n::cue {color:red;}\n\nNOTE private\nmore\n\nidentifier\n00:00.000 --> 00:01.020 line:70% align:start\n<v Sam><c.blue>Tea &amp; <00:00.500>coffee</c>\n\n00:01:22.000 --> 00:01:25.500\n&lt;Hello&gt; 🌐";
    let t = Track::parse(file.as_bytes(), true).unwrap();
    assert_eq!(t.cues.len(), 2);
    assert_eq!(t.at(0, 0).as_deref(), Some("Tea & coffee"));
    assert!(t.at(0, 100).is_none());
    assert!(t.at(1020, 0).is_none());
    assert_eq!(t.at(82000, 0).as_deref(), Some("<Hello> 🌐"));
    assert!(t.at(85500, 0).is_none());
}
#[test]
fn invalid_sidecars_and_excessive_inputs_do_not_arm() {
    for bad in [
        "",
        "0",
        "00:01.000 --> 00:02.000\nMissing hours",
        "00:00:60,000 --> 00:01:01,500\nseconds",
        "00:01:00,200 --> 00:01:00,200\nempty",
        "00:00:00.000 --> 00:00:01.000\n<b></b>",
        "00:00:00.000 --> 00:00:01.000\nfirst\n00:00:02.000 --> 00:00:03.000\nsecond",
        "00:00:00,000 --> 00:00:01,000\na\0b",
    ] {
        assert!(Track::parse(bad.as_bytes(), false).is_err(), "{bad}");
    }
    assert!(Track::parse(&[255, 255], true).is_err());
    assert!(
        Track::parse(
            b"WEBVTT\nX-TIMESTAMP-MAP=anything\n\n00:01.000 --> 00:02.000\nOne",
            true
        )
        .is_err()
    );
    assert!(
        Track::parse(
            "00:00:00,000 --> 00:00:01,000\na\n\n".repeat(5).as_bytes(),
            false
        )
        .is_err()
    );
    assert!(Track::parse(&vec![0; 2 * 1024 * 1024 + 1], false).is_err());
    assert!(validate(&"a".repeat(513)).is_err());
    assert!(validate("a\nb\nc\nd\ne\nf\ng").is_err());
    assert!(validate("   ").is_err());
}
#[test]
fn chosen_local_file_is_snapshotted_and_never_reloaded() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("Caption.VTT");
    std::fs::write(&file, "WEBVTT\n\n00:00.000 --> 00:00.900\nHello").unwrap();
    let track = Track::open(&file).unwrap();
    std::fs::write(&file, "changed").unwrap();
    assert_eq!(track.at(420, 0).as_deref(), Some("Hello"));
    assert!(Track::open(&file).is_err());
    assert!(Track::open(tmp.path()).is_err());
    assert!(Track::open(std::path::Path::new("other.srt")).is_err());
    assert!(Track::open(std::path::Path::new("//remote/subtitle.vtt")).is_err());
}
#[test]
fn sidecar_follows_only_approved_decoder_and_playhead() {
    let track = Track::parse(
        b"WEBVTT\n\n00:00.000 --> 00:01.000\nOne\n\n00:02.000 --> 00:03.000\nTwo",
        true,
    )
    .unwrap();
    let id = Arc::new(());
    let feed = Feed::Sidecar(Arc::downgrade(&id));
    let read = |source: &Arc<()>, ms, visible| {
        feed.frame(
            Instant::now(),
            Some(&track),
            Some(Clock {
                identity: source,
                ms,
                visible,
            }),
            0,
        )
    };
    assert_eq!(read(&id, 300, true).unwrap().text.as_deref(), Some("One"));
    assert!(read(&id, 1100, true).unwrap().text.is_none());
    assert!(read(&id, 2100, false).unwrap().text.is_none());
    for _ in 0..3 {
        assert_eq!(read(&id, 2100, true).unwrap().text.as_deref(), Some("Two"));
    }
    assert_eq!(read(&id, 0, true).unwrap().text.as_deref(), Some("One"));
    assert!(read(&Arc::new(()), 0, true).is_none());
    assert!(feed.frame(Instant::now(), Some(&track), None, 0).is_none());
    drop(id);
    assert!(read(&Arc::new(()), 0, true).is_none());
}
#[test]
fn manual_timeouts_are_per_item_and_hold_is_explicit() {
    let start = Instant::now();
    let message = |timeout| Feed::Manual {
        text: Arc::from("Live"),
        started: start,
        timeout,
    };
    let timed = message(Some(7));
    let at = |seconds| start + Duration::from_secs(seconds);
    let display = timed.frame(at(5), None, None, 0).unwrap();
    assert!(display.visible(5).is_none());
    assert_eq!(display.visible(7).as_deref(), Some("Live"));
    assert!(timed.frame(at(7), None, None, 0).is_none());
    assert_eq!(
        message(None)
            .frame(at(800), None, None, 0)
            .unwrap()
            .visible(1)
            .as_deref(),
        Some("Live")
    );
    assert!(Display::default().visible(60).is_none());
}

#[test]
fn native_item_preserves_upstream_options_while_editing_only_local_style() {
    use super::{Caption, Change::*, apply};
    use crate::show::Layer;
    use serde_json::json;
    let mut items = vec![
        json!({"type":"captions","style":"left:80px;top:760px;width:1760px;height:260px;","captions":{"roomId":"test-room","language":"fr-FR","showtime":"3","style":"font-size:45px;color:#ffdd00;letter-spacing:1px;","googlekey":"ignored","translate":"es"},"lines":[]}),
    ];
    let layer = Layer::read(0, &items[0]);
    assert!(!layer.editable && layer.widget.is_some());
    let item = Caption::read(&items[0]);
    assert_eq!(item.seconds, 3);
    assert_eq!(item.points, 45.);
    assert!(!format!("{item:?}").contains("ignored"));
    for c in [
        Time(0, -10),
        Size(0, 4),
        Ink(0, 0xffffff),
        Align(0),
        Bold(0),
        Backdrop(0),
        Place(0, 50),
    ] {
        apply(&mut items, c).unwrap();
    }
    let data = &items[0]["captions"];
    assert_eq!(data["showtime"], 1);
    assert_eq!(data["language"], "fr-FR");
    assert_eq!(data["roomId"], "test-room");
    assert_eq!(data["googlekey"], "ignored");
    assert_eq!(data["translate"], "es");
    assert!(
        data["style"]
            .as_str()
            .unwrap()
            .contains("letter-spacing:1px")
    );
    assert_eq!(Layer::read(0, &items[0]).bounds[1], 50.);
    items[0]["locked"] = json!(true);
    assert!(apply(&mut items, Remove(0)).is_err());
    apply(&mut items, Add).unwrap();
    assert_eq!(items[1]["type"], "captions");
    apply(&mut items, Remove(1)).unwrap();
    assert_eq!(items.len(), 1);
}
