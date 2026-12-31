use super::{Format::*, render};
use crate::{Show, chords, text};
use serde_json::json;

fn source() -> Show {
    // Synthetic placement markers, no song material or playback.
    let mut s = Show::new(
        "Test A & B",
        &[
            ("Verse 2", "🌍 Entry <A>\nSecond row"),
            ("Verse 2", "Child page"),
            ("Chorus", "Return point"),
            ("Bridge", "disabled page"),
        ],
    );
    s.data["meta"] = json!({
        "author":"Crew <One> & editor", "key":"X", "number":"72", "CCLI":317,
        "copyright":"Test ©", "notes":"private metadata"
    });
    let ids = s.cues.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    let parent = &mut s.data["slides"][&ids[0]];
    parent["children"] = json!([ids[1]]);
    parent["notes"] = json!("private notes");
    let line = &mut parent["items"][0]["lines"][0];
    line["text"] = json!([{"value":"🌍 "},{"value":"Entry <A>"}]);
    line["chords"] = json!([{"pos":9,"key":"Y"},{"pos":3,"key":"X"}]);
    let items = parent["items"].as_array_mut().unwrap();
    for options in [
        json!({"hidden":true}),
        json!({"disabled":true}),
        json!({"private":true}),
        json!({"style":"opacity:0;"}),
        json!({"type":"notes"}),
        json!({"type":"camera"}),
    ] {
        let mut item = crate::show::make_item("private layer");
        item.as_object_mut()
            .unwrap()
            .extend(options.as_object().unwrap().clone());
        items.push(item);
    }
    s.data["slides"][&ids[1]]["group"] = serde_json::Value::Null;
    s.data["slides"][&ids[2]]["items"][0]["lines"][0]["chords"] = json!([{"pos":0,"key":"Z"}]);
    let layout = s.layout().to_string();
    s.data["layouts"][&layout]["notes"] = json!("private layout note");
    let order = s.order();
    order.remove(1);
    order[2]["disabled"] = json!(true);
    order.push(order[0].clone());
    order.push(order[1].clone());
    s.compile().unwrap();
    s
}

#[test]
fn all_formats_use_visible_text_only_and_ignore_private_production_data() {
    let show = source();
    let original = show.data.clone();
    for format in [Lyrics, Text, OpenSong, ChordPro] {
        let encoded = render(&show, format).unwrap();
        assert!(
            !encoded.contains("private") && !encoded.contains("disabled"),
            "{format:?}"
        );
        assert!(encoded.contains("Child page"));
    }
    assert_eq!(original, show.data);
    let mut empty = source();
    for item in empty.order() {
        item["disabled"] = json!(true);
    }
    empty.compile().unwrap();
    for format in [Lyrics, Text, OpenSong, ChordPro] {
        assert!(render(&empty, format).is_err());
    }
}

#[test]
fn plain_text_and_inline_text_follow_active_layout_including_children() {
    let s = source();
    let plain = render(&s, Lyrics).unwrap();
    assert_eq!(
        plain,
        "[Verse 2]\n🌍 Entry <A>\nSecond row\n\nChild page\n\n[Chorus]\nReturn point\n\n[Verse 2]\n🌍 Entry <A>\nSecond row\n\nChild page\n\n[Chorus]\nReturn point\n"
    );
    let read = text::text_show("Read", &plain, false).unwrap();
    assert_eq!(read.cues.len(), 6);
    assert_eq!(read.cues[0].text.as_ref(), "🌍 Entry <A>\nSecond row");
    assert_eq!(read.cues[1].group, "Verse 2");
    let annotated = render(&s, Text).unwrap();
    assert_eq!(annotated.matches("🌍 [X]Entry [Y]<A>").count(), 2);
    assert_eq!(annotated.matches("[Z]Return point").count(), 2);
}

#[test]
fn native_open_song_and_chordpro_roundtrip_unicode_positions_repeats_and_metadata() {
    let s = source();
    let temp = tempfile::tempdir().unwrap();
    for format in [OpenSong, ChordPro] {
        let path = temp.path().join(format.suggested(s.name()));
        format.write(&s, path.clone()).unwrap();
        let read = text::load(&path).unwrap();
        assert_eq!(read.name(), s.name());
        assert_eq!(read.data["meta"]["author"], s.data["meta"]["author"]);
        assert_eq!(read.data["meta"]["number"], "72");
        assert_eq!(read.data["meta"]["CCLI"], "317");
        assert_eq!(read.cues.len(), 6);
        for (i, c) in read.cues.iter().enumerate() {
            assert!(c.notes.is_empty());
            let layer = &c.layers[0];
            let expected = [
                "🌍 [X]Entry [Y]<A>\nSecond row",
                "Child page",
                "[Z]Return point",
            ][i % 3];
            assert_eq!(
                chords::encode(&layer.text, layer.chords.as_deref()),
                expected
            );
        }
        if format == OpenSong {
            let xml = std::fs::read_to_string(path).unwrap();
            assert!(xml.contains("<presentation>V2 C V2 C</presentation>"));
            assert!(xml.contains(".   X     Y"));
            assert!(xml.contains("&lt;A&gt;"));
            assert_eq!(read.cues[0].id, read.cues[3].id);
            assert!(read.cues[1].child);
        }
    }
}

#[test]
fn opensong_child_masks_are_distinct_and_reserved_prefixes_are_literal() {
    let mut s = source();
    let child = s.cues[1].id.clone();
    s.order()[3]["children"] = json!({(child):{"disabled":true}});
    s.compile().unwrap();
    let xml = render(&s, OpenSong).unwrap();
    let read = text::xml_show("Test", &xml).unwrap();
    assert_eq!(read.cues.len(), 5);
    assert_eq!(
        read.cues
            .iter()
            .filter(|c| c.text.as_ref() == "Child page")
            .count(),
        1
    );
    let s = Show::new("Safe", &[("Intro", ";public line\n.annotation\n---")]);
    let read = text::xml_show("Test", &render(&s, OpenSong).unwrap()).unwrap();
    assert_eq!(read.cues[0].text, s.cues[0].text);
    assert!(read.cues[0].notes.is_empty());
}

#[test]
fn open_song_rejects_lossy_notation_and_chordpro_preserves_it() {
    let mut show = Show::new(
        "Demo",
        &[("Chorus", "Row\n{title: literal}\n#literal\n[a]_|")],
    );
    let id = show.cues[0].id.clone();
    show.data["slides"][id]["items"][0]["lines"][0]["chords"] = json!([
        {"key":"X","pos":0},{"key":"Y","pos":0},{"key":"Z","pos":5}
    ]);
    show.compile().unwrap();
    assert!(render(&show, OpenSong).is_err());
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("copy.cho");
    ChordPro.write(&show, path.clone()).unwrap();
    let copy = text::load(&path).unwrap();
    assert_eq!(copy.name(), "Demo");
    assert_eq!(
        copy.cues[0].text.as_ref(),
        "Row  \n{title: literal}\n#literal\n[a]_|"
    );
    let marks = copy.cues[0].layers[0].chords.as_ref().unwrap().marks(0);
    assert_eq!(marks.iter().map(|m| m.pos).collect::<Vec<_>>(), [0, 0, 5]);
}

#[test]
fn chooser_uses_safe_names_respects_extension_and_never_overwrites_existing_files() {
    let tmp = tempfile::tempdir().unwrap();
    let show = source();
    assert_eq!(Lyrics.suggested("COM1"), "Song.txt");
    assert!(!OpenSong.suggested("../folder:export").contains(['/', ':']));
    assert!(OpenSong.destination("relative.xml".into()).is_err());
    assert!(
        OpenSong
            .destination("//remote/share/lyrics.xml".into())
            .is_err()
    );
    assert!(OpenSong.destination(tmp.path().join("song.show")).is_err());
    let stem = tmp.path().join("copy");
    std::fs::write(stem.with_extension("txt"), "original").unwrap();
    assert!(Lyrics.write(&show, stem.clone()).is_err());
    assert_eq!(
        std::fs::read_to_string(stem.with_extension("txt")).unwrap(),
        "original"
    );
    OpenSong.write(&show, stem.clone()).unwrap();
    assert!(stem.with_extension("xml").is_file());
    let mut bad = source();
    let id = bad.cues[0].id.clone();
    bad.data["slides"][id]["items"][0]["lines"][0]["chords"][0]["pos"] = json!(u64::MAX);
    bad.compile().unwrap();
    assert!(ChordPro.write(&bad, stem.clone()).is_err());
    assert!(!stem.with_extension("cho").exists());
    assert!(render(&bad, OpenSong).is_err());
}
