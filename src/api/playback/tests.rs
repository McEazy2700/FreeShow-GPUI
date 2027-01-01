use super::{Access, Kind, Lists, Playlist, Project, Selector, Source, Start, Verified, files};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn wave(dir: &Path, name: &str) -> PathBuf {
    let file = dir.join(name);
    fs::write(&file, b"RIFF1234WAVEexample").unwrap();
    file
}
fn start(id: &str) -> Start {
    Start::parse(&json!({"action":"start_playlist","id":id})).unwrap()
}

#[test]
fn media_requests_never_accept_urls_relative_names_nested_inputs_or_path_overrides() {
    for request in [
        json!({"action":"play_audio","path":"https://example.invalid/sample.mp3"}),
        json!({"action":"play_audio","path":"../local.wav"}),
        json!({"action":"play_media","path":"//device/folder/sample.mp4"}),
        json!({"action":"play_media","path":"\\\\device\\folder\\sample.mp4"}),
        json!({"action":"play_media","id":"m","url":"https://example.invalid"}),
        json!({"action":"play_media","id":"m","index":1}),
        json!({"action":"play_media","id":"m","data":{"type":"player"}}),
        json!({"action":"play_media","id":"m","data":{"type":"video","loop":"true"}}),
        json!({"action":"play_audio","id":"m","channelId":"deck_b"}),
        json!({"action":"start_audio_effect","id":"m","data":{"path":"other.wav"}}),
        json!({"action":"start_playlist","id":"m","channelId":"main"}),
        json!({"action":"start_playlist","id":"m","value":"name"}),
        json!({"action":"name_start_playlist","value":"{speaker_notes}"}),
        json!({"action":"start_playlist","id":"m","callbackUrl":"https://example.invalid"}),
        json!({"action":"start_audio_effect","id":"../unlisted.wav"}),
    ] {
        assert!(Start::parse(&request).is_err(), "{request}");
    }
    let command = Start::parse(&json!({"action":"play_media","id":"local"})).unwrap();
    assert!(matches!(
        command.0,
        Selector::File {
            audio: false,
            repeat: true,
            muted: true,
            ..
        }
    ));
    let command=Start::parse(&json!({"action":"play_media","id":"local","data":{"type":"video","loop":false,"muted":false}})).unwrap();
    assert!(matches!(
        command.0,
        Selector::File {
            kind: Some(Kind::Video),
            repeat: false,
            muted: false,
            ..
        }
    ));
}

#[test]
fn library_membership_is_insufficient_without_an_exact_local_approval() {
    let dir = tempfile::tempdir().unwrap();
    let file = wave(dir.path(), "local.wav");
    let other = wave(dir.path(), "other.wav");
    let mut p = Project::empty();
    p.audio = vec![file.clone(), other.clone()];
    let lists = Lists::new();
    let mut session = Access::default();
    let request = |path: &Path| Start::parse(&json!({"action":"play_audio","path":path})).unwrap();
    assert!(session.select(&request(&file), &p, &lists).is_err());
    let source = Source::file(file.clone(), true).unwrap();
    session
        .add(source.clone().validate().unwrap(), &p, &lists)
        .unwrap();
    assert!(session.can_add(&source).is_err());
    let granted = session.select(&request(&file), &p, &lists).unwrap();
    assert!(!format!("{:?}", request(&file)).contains("local.wav"));
    assert!(
        !granted
            .summary()
            .to_string()
            .contains(dir.path().file_name().unwrap().to_str().unwrap())
    );
    let key = &granted.key;
    let fx = Start::parse(&json!({"action":"start_audio_effect","id":key})).unwrap();
    assert!(session.select(&fx, &p, &lists).is_ok());
    assert!(session.select(&request(&other), &p, &lists).is_err());
    assert!(
        session
            .select(
                &Start::parse(&json!({"action":"play_media","id":key})).unwrap(),
                &p,
                &lists
            )
            .is_err()
    );
    assert!(Start::parse(&json!({"action":"play_audio","id":key,"path":file})).is_err());
    p.audio.remove(0);
    assert!(session.select(&fx, &p, &lists).is_err());
    p.audio.push(file);
    session.grants.clear();
    assert!(session.select(&fx, &p, &lists).is_err());
}

#[test]
fn playlist_name_must_be_unique_and_the_reviewed_snapshot_must_match() {
    let dir = tempfile::tempdir().unwrap();
    let path = wave(dir.path(), "sample.wav");
    let mut list = Playlist {
        name: "Arrival".into(),
        ..Default::default()
    };
    list.insert(path);
    let mut lists = Lists::from([("morning".to_owned(), list.clone())]);
    let p = Project::empty();
    let mut access = Access::default();
    let review = Source::playlist("morning", &list).unwrap();
    assert!(access.select(&start("morning"), &p, &lists).is_err());
    access.add(review.validate().unwrap(), &p, &lists).unwrap();
    let name = Start::parse(
        &json!({"action":"name_start_playlist","value":"ARRIVAL","channelId":"deck_b"}),
    )
    .unwrap();
    assert!(matches!(&name.0, Selector::Playlist { deck: Some(1), .. }));
    let grant = access.select(&name, &p, &lists).unwrap();
    assert_eq!(grant.key, "morning");
    assert!(!grant.summary().to_string().contains("sample.wav"));
    assert!(access.list_allowed("morning", &list));
    lists.insert("evening".into(), list.clone());
    assert!(access.select(&name, &p, &lists).is_err());
    assert!(access.select(&start("morning"), &p, &lists).is_ok());
    lists.get_mut("morning").unwrap().gpui_cues[0].start_ms = 123;
    assert!(access.select(&start("morning"), &p, &lists).is_err());
    let mut invalid = list.clone();
    invalid.gpui_cues.clear();
    assert!(Source::playlist("morning", &invalid).is_err());
}

#[test]
fn reviewed_tracks_revalidate_before_any_future_deck_transition() {
    let folder = tempfile::tempdir().unwrap();
    let mut list = Playlist::default();
    let path = wave(folder.path(), "valid.wav");
    list.insert(path.clone());
    list.reviewed = Some(files::tracks(&list).unwrap());
    assert!(
        list.reviewed.as_ref().unwrap()[0]
            .verify_track(&path)
            .is_ok()
    );
    let stored = serde_json::to_value(&list).unwrap();
    assert!(stored.get("reviewed").is_none());
    let restored: Playlist = serde_json::from_value(stored).unwrap();
    assert!(restored.reviewed.is_none());
    fs::write(&path, b"RIFF1234WAVEfull replacement").unwrap();
    assert!(
        list.reviewed.as_ref().unwrap()[0]
            .verify_track(&path)
            .is_err()
    );
    fs::write(&path, b"#EXTM3U\nunsupported").unwrap();
    assert!(files::tracks(&list).is_err());
}

#[test]
fn video_and_still_reviews_validate_container_and_prepare_a_bgra_snapshot() {
    let folder = tempfile::tempdir().unwrap();
    let clip = folder.path().join("clip.mp4");
    fs::write(&clip, b"#EXTM3U\nunsupported").unwrap();
    assert!(files::review(&clip, Kind::Video).is_err());
    fs::write(&clip, b"1234ftypisom0000").unwrap();
    let (stamp, frame) = files::review(&clip, Kind::Video).unwrap();
    assert!(frame.is_none());
    fs::write(&clip, b"1234ftypisom").unwrap();
    assert!(stamp.verify(&clip, Kind::Video).is_err());
    let still = folder.path().join("background.png");
    image::RgbaImage::from_pixel(16, 9, image::Rgba([10, 20, 30, 255]))
        .save(&still)
        .unwrap();
    let grant = Source::file(still.clone(), false)
        .unwrap()
        .validate()
        .unwrap();
    let Verified::File {
        image: Some(frame),
        stamp,
    } = grant.verified
    else {
        panic!("Expected reviewed image")
    };
    assert_eq!(&frame.as_bytes(0).unwrap()[..4], &[30, 20, 10, 255]);
    fs::remove_file(&still).unwrap();
    assert!(stamp.verify(&still, Kind::Image).is_err());
}

#[cfg(unix)]
#[test]
fn file_replaced_by_a_symlink_is_rejected_even_with_the_same_apparent_size() {
    let folder = tempfile::tempdir().unwrap();
    let path = wave(folder.path(), "a.wav");
    let other = wave(folder.path(), "b.wav");
    let (stamp, _) = files::review(&path, Kind::Audio).unwrap();
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(other, &path).unwrap();
    assert!(stamp.verify_track(&path).is_err());
    assert!(files::review(&path, Kind::Audio).is_err());
}

#[test]
fn changing_a_future_file_after_approval_blocks_its_voice_on_the_deck() {
    use crate::audio::deck::{Deck, Stream};
    use freeshow_media::{Control, Endpoint, Status};
    struct Silent;
    impl Stream for Silent {
        fn start(path: &Path, _: u8, _: Option<Endpoint>) -> anyhow::Result<Self> {
            assert!(
                path.ends_with("one.wav"),
                "The stale second file reached the player"
            );
            Ok(Self)
        }
        fn sample(&self) -> anyhow::Result<Status> {
            Ok(Status::default())
        }
        fn command(&self, _: Control) -> anyhow::Result<()> {
            Ok(())
        }
    }
    let folder = tempfile::tempdir().unwrap();
    let mut list = Playlist {
        looping: false,
        ..Default::default()
    };
    list.insert(wave(folder.path(), "one.wav"));
    list.insert(wave(folder.path(), "two.wav"));
    list.reviewed = Some(files::tracks(&list).unwrap());
    let mut deck = Deck::<Silent>::play("approved".into(), list, 0, 0, 42, None, None).unwrap();
    fs::write(
        folder.path().join("two.wav"),
        b"RIFF1234WAVEguarded replacement",
    )
    .unwrap();
    assert!(deck.step(false).is_err());
}
