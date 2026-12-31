use super::{Budget, Show, media_path, openlyrics, rtf, wire};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;
use std::{fs, path::Path, sync::Arc};

#[test]
fn rich_text_scopes_unicode_codepages_and_hidden_destinations() {
    let source =
        br#"{\rtf1\ansi\ansicpg1252{\fonttbl{\f0 Arial;}}{\colortbl;\red255\green128\blue64;}
\qc\fs80 Start {\b\cf1 bold} and \u-10179?\u-8704?\line
caf\'e9\tab waiting{\*\unknown private}{\pict not shown}{\v hidden}\par}"#;
    let text = rtf::read(source, 1.5, &mut Budget::default()).unwrap();
    assert_eq!(text.plain, "Start bold and 😀\ncafé\twaiting");
    assert_eq!(text.lines.len(), 2);
    let spans = text.lines[0]["text"].as_array().unwrap();
    assert_eq!(spans[1]["value"], "bold");
    let style = spans[1]["style"].as_str().unwrap();
    assert!(
        style.contains("font-weight:bold")
            && style.contains("#ff8040")
            && style.contains("60.00px")
    );
    let data = br#"{\rtf1\ansi\ansicpg1251 \'cf\'f0\'e8\'e2\'e5\'f2}"#;
    assert_eq!(
        rtf::read(data, 1., &mut Budget::default()).unwrap().plain,
        "Привет"
    );
}
#[test]
fn malformed_rtf_and_wire_data_never_becomes_a_partial_slide() {
    let nested = format!("{{\\rtf1 {}}}", "{".repeat(200));
    for bad in [
        r"{\rtf1 partial",
        r"{\rtf1 x\bin99 data}",
        r"{\rtf1\u-999999?}",
        r"{\rtf1\'ZZ}",
        r"{\rtf1 x}visible",
        &nested,
    ] {
        assert!(
            rtf::read(bad.as_bytes(), 1., &mut Budget::default()).is_err(),
            "{bad}"
        );
    }
    for bad in [
        &[0u8][..],
        &[0xff; 16],
        &[0x12, 0xfb, 0xfa, 3],
        &[0x0a, 80, 0],
    ] {
        assert!(wire::read(bad, Path::new("broken.pro")).is_err());
    }
}
#[test]
fn xml_v4_v5_and_v6_keep_groups_notes_bounds_media_and_repeats() {
    let tmp = tempfile::tempdir().unwrap();
    let message = STANDARD.encode("Résumé");
    let rtf = STANDARD.encode(br#"{\rtf1\ansi\b Welcome\par Everyone}"#);
    let image = tmp.path().join("Art image.jpg");
    fs::write(&image, b"fixture").unwrap();
    let slide = format!(
        r#"<RVDisplaySlide label="Open" notes="Only stage"><RVMediaCue><RVVideoElement source="Art%20image.jpg"/></RVMediaCue><array rvXMLIvarName="displayElements"><RVTextElement><RVRect3D rvXMLIvarName="position">10 20 0 900 400 0</RVRect3D><NSString rvXMLIvarName="PlainText">{message}</NSString><NSString rvXMLIvarName="RTFData">{rtf}</NSString></RVTextElement></array></RVDisplaySlide>"#
    );
    let second = format!(
        r#"<RVDisplaySlide enabled="false"><displayElements><RVTextElement><NSString rvXMLIvarName="PlainText">{message}</NSString></RVTextElement></displayElements></RVDisplaySlide>"#
    );
    for version in 4..=6 {
        let body = if version == 4 {
            format!("<slides>{slide}</slides>")
        } else {
            let key = if version == 5 { "groups" } else { "array" };
            format!(
                r#"<{key}><RVSlideGrouping name="Start" uuid="A" color="1 0.5 0 1"><array>{slide}{second}</array></RVSlideGrouping></{key}><array><RVSongArrangement uuid="arr" name="Repeat"><array><NSString>A</NSString><NSString>A</NSString></array></RVSongArrangement></array>"#
            )
        };
        let path = tmp.path().join(format!("service.pro{version}"));
        fs::write(&path,format!(r#"<RVPresentationDocument docTypeSize="1280 720" CCLIAuthor="Host" selectedArrangement="arr">{body}</RVPresentationDocument>"#)).unwrap();
        let show = crate::text::load(&path).unwrap();
        assert_eq!(show.cues[0].text.as_str(), "Welcome\nEveryone");
        assert_eq!(show.cues[0].notes.as_str(), "Only stage");
        assert_eq!(show.cues[0].layers[0].bounds, [15., 30., 1350., 600.]);
        assert_eq!(show.cues[0].image.as_ref(), Some(&image));
        assert_eq!(show.data["meta"]["author"], "Host");
        if version > 4 {
            assert_eq!(show.cues.len(), 4);
            assert!(show.cues[1].disabled && show.cues[1].child);
            assert_eq!(show.cues[1].text.as_str(), "Résumé");
            assert!(Arc::ptr_eq(&show.cues[0].layers, &show.cues[2].layers));
            assert_eq!(show.data["layouts"][show.layout()]["name"], "Repeat");
        }
    }
}

fn var(mut n: u64) -> Vec<u8> {
    let mut out = vec![];
    while n >= 128 {
        out.push((n as u8) | 128);
        n >>= 7;
    }
    out.push(n as u8);
    out
}
fn bytes(n: u64, d: impl AsRef<[u8]>) -> Vec<u8> {
    let raw = d.as_ref();
    [var(8 * n + 2), var(raw.len() as u64), raw.to_vec()].concat()
}
fn uuid(n: u64, v: &str) -> Vec<u8> {
    bytes(n, bytes(1, v))
}
fn num(n: u64, v: u64) -> Vec<u8> {
    [var(n * 8), var(v)].concat()
}
fn double(n: u64, v: f64) -> Vec<u8> {
    [var(n * 8 + 1), v.to_le_bytes().to_vec()].concat()
}
fn pair(k: u64, x: f64, y: f64) -> Vec<u8> {
    bytes(k, [double(1, x), double(2, y)].concat())
}
fn pro7() -> Vec<u8> {
    let text = bytes(
        13,
        [bytes(5, br"{\rtf1\ansi Event schedule}"), num(6, 2)].concat(),
    );
    let rect = bytes(3, [pair(1, 0., 96.), pair(2, 1024., 200.)].concat());
    let fill = bytes(
        9,
        [
            num(4, 1),
            bytes(1, [vec![13], 0.25f32.to_le_bytes().to_vec()].concat()),
        ]
        .concat(),
    );
    let element = bytes(1, bytes(1, [rect, fill, text].concat()));
    let base = bytes(1, [pair(6, 1024., 576.), element].concat());
    let notes = bytes(2, bytes(1, br"{\rtf1\ansi Look up}"));
    let action = bytes(10, bytes(23, bytes(2, [base, notes].concat())));
    let cue = bytes(13, [uuid(1, "cue1"), num(12, 1), action].concat());
    let group = bytes(
        12,
        [
            bytes(1, [uuid(1, "group"), bytes(2, "Welcome")].concat()),
            uuid(2, "cue1"),
        ]
        .concat(),
    );
    let arr = bytes(
        11,
        [
            uuid(1, "a"),
            bytes(2, "Twice"),
            uuid(3, "group"),
            uuid(3, "group"),
        ]
        .concat(),
    );
    [
        uuid(2, "source"),
        bytes(3, "Meeting"),
        uuid(10, "a"),
        arr,
        group,
        cue,
        bytes(14, [num(6, 123), bytes(1, "Ada")].concat()),
        bytes(99, "unknown"),
    ]
    .concat()
}
#[test]
fn protobuf_uses_selected_arrangement_and_shares_pro_extension_with_chordpro() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("meeting.pro");
    fs::write(&path, pro7()).unwrap();
    let s = crate::text::load(&path).unwrap();
    assert_eq!(s.name(), "Meeting");
    assert_eq!(s.data["meta"]["CCLI"], "123");
    assert_eq!(s.cues.len(), 2);
    assert_eq!(s.cues[0].group, "Welcome");
    assert_eq!(s.cues[0].text.as_str(), "Event schedule");
    assert_eq!(s.cues[0].notes.as_str(), "Look up");
    let layer = &s.cues[0].layers[0];
    assert_eq!(layer.bounds, [0., 180., 1920., 375.]);
    assert_eq!(layer.vertical, "flex-end");
    assert!(layer.panel.is_some());
    assert!(!s.cues[0].disabled);
    fs::write(&path, "{title: Meeting}\n[Am]Ready").unwrap();
    assert_eq!(
        crate::text::load(&path).unwrap().cues[0].text.as_str(),
        "Ready"
    );
}

#[test]
fn openlyrics_roundtrips_unicode_chords_order_and_metadata_without_private_notes() {
    let xml = r#"<song><properties><titles><title>Doors &amp; Signs</title></titles><authors><author>Ada</author></authors><verseOrder>v1 c1 v1</verseOrder><ccliNo>123</ccliNo></properties><lyrics><verse name="v1"><lines>🌿<chord name="Am"/>Start<br/>Next</lines><lines>One &lt; Two</lines></verse><verse name="c1"><lines>Close</lines></verse></lyrics></song>"#;
    let mut s = crate::text::xml_show("meeting", xml).unwrap();
    s.data["slides"][&s.cues[0].id]["notes"] = json!("Private note");
    s.compile().unwrap();
    let out = String::from_utf8(openlyrics(&s).unwrap()).unwrap();
    assert!(!out.contains("Private note"));
    assert_eq!(out.matches("<verse name=").count(), 2);
    let copy = crate::text::xml_show("meeting", &out).unwrap();
    assert_eq!(copy.name(), "Doors & Signs");
    assert_eq!(copy.cues.len(), 5);
    assert_eq!(copy.cues[1].text.as_str(), "One < Two");
    assert_eq!(copy.cues[0].id, copy.cues[3].id);
    assert_eq!(copy.data["meta"]["CCLI"], "123");
    assert_eq!(
        copy.cues[0].layers[0].chords.as_ref().unwrap().marks(0)[0].pos,
        2
    );
    let mut empty = Show::new("Empty", &[("Intro", "Hidden")]);
    empty.order()[0]["disabled"] = json!(true);
    empty.compile().unwrap();
    assert!(openlyrics(&empty).is_err());
}
#[test]
fn never_resolve_remote_or_escaping_media() {
    for name in [
        "//remote/logo.jpg",
        "https://host/clip.mp4",
        "../image.png",
        "%2e%2e/a.jpg",
        "file://remote/data.jpg",
        "file:////host/clip.mp4",
        "file.exe",
    ] {
        assert!(
            media_path(name, Path::new("source.pro")).is_none(),
            "{name}"
        );
    }
}
