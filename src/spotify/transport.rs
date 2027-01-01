//! Parser coverage without sockets, external applications or audio sessions.
use super::{Command, parse, sample};
use crate::spotify::Action;
use serde_json::json;
#[test]
fn spotify_commands_cannot_select_targets_or_supply_media() {
    let project = sample();
    for (key, expected) in [
        ("spotify_play", Action::Play),
        ("spotify_pause", Action::Pause),
        ("spotify_previous", Action::Previous),
        ("spotify_next", Action::Next),
        ("spotify_fade_out", Action::Fade),
    ] {
        assert_eq!(
            parse(&json!({"action":key}), &project, 0).unwrap(),
            Command::Spotify(expected)
        );
        for field in ["id", "session", "data", "url", "value", "track", "outputId"] {
            let mut v = json!({"action":key});
            v[field] = json!("untrusted");
            assert!(parse(&v, &project, 0).is_err());
        }
    }
}
