//! Resolve media references and legacy and current layout actions. Only known
//! local transport actions run here. Unknown triggers remain in the source.
use crate::{
    show::{Cue, Show, local_file, string},
    video,
};
use serde_json::Value;
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    pub path: PathBuf,
    pub repeat: bool,
    pub muted: bool,
}
impl Motion {
    pub fn read(media: &Value, path: &std::path::Path) -> Option<Arc<Self>> {
        video::video(path).then(|| {
            Arc::new(Self {
                path: path.into(),
                repeat: media["loop"] != false,
                muted: media["muted"] != false,
            })
        })
    }
}
pub fn has(options: &Value, key: &str, legacy: &str) -> bool {
    let a = &options["actions"];
    a[legacy] == true
        || a["slideActions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| v["enabled"] != false)
            .filter(|v| crate::macros::immediate(v))
            .flat_map(|v| v["triggers"].as_array().into_iter().flatten())
            .any(|v| string(v).split(':').next() == Some(key))
}
pub struct Actions {
    pub clear_background: bool,
    pub clear_overlays: bool,
    pub clear_audio: bool,
    pub stop_timers: bool,
    pub next_after_media: bool,
    pub audio: Option<PathBuf>,
}
impl Actions {
    pub fn read(show: &Show, cue: &Cue) -> Self {
        let opts = show.options(cue);
        let audio = opts["audio"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(|key| show.data["media"][key]["path"].as_str())
            .map(PathBuf::from)
            .find(|p| local_file(p));
        Self {
            audio,
            clear_background: has(opts, "clear_background", "clearBackground")
                || opts["background"] == "",
            clear_overlays: has(opts, "clear_overlays", "clearOverlays"),
            clear_audio: has(opts, "clear_audio", "clearAudio"),
            stop_timers: has(opts, "stop_timers", "stopTimers"),
            next_after_media: has(opts, "next_after_media", "nextAfterMedia"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn disabled_and_one_shot_media_do_not_leak_into_following_slides() {
        let mut s = Show::new(
            "Test",
            &[
                ("A", "a"),
                ("B", "b"),
                ("C", "c"),
                ("D", "d"),
                ("E", "e"),
                ("F", "f"),
            ],
        );
        s.data["media"] = json!({"a":{"path":"a.jpg"},"b":{"path":"other.mp4"},"c":{"path":"short.mp4","loop":false,"muted":false}});
        let order = s.order();
        order[0]["background"] = json!("a");
        order[1]["disabled"] = json!(true);
        order[1]["background"] = json!("b");
        order[3]["background"] = json!("c");
        order[5]["actions"] = json!({"slideActions":[{"triggers":["clear_background","clear_audio"]}],"clearOverlays":true});
        s.compile().unwrap();
        assert_eq!(s.cues[2].image.as_ref().unwrap().to_str(), Some("a.jpg"));
        assert!(s.cues[3].image.is_none());
        let m = s.cues[3].motion.as_ref().unwrap();
        assert!(!m.muted && !m.repeat);
        assert!(s.cues[4].motion.is_none() && s.cues[4].image.is_none());
        let actions = Actions::read(&s, &s.cues[5]);
        assert!(actions.clear_background && actions.clear_audio && actions.clear_overlays);
    }
    #[test]
    fn child_actions_clear_inherited_background_and_keep_unknown_fields() {
        let mut s = Show::new("Test", &[("A", "a"), ("B", "b"), ("C", "c")]);
        let child = s.cues[1].id.clone();
        let parent = s.cues[0].id.clone();
        s.order().remove(1);
        s.data["slides"][parent]["children"] = json!([child]);
        s.data["media"] = json!({"a":{"path":"some.mp4"},"b":{"path":"sound.wav"}});
        s.order()[0]["background"] = json!("a");
        s.order()[0]["children"][&child] =
            json!({"actions":{"clearBackground":true,"unrecognized":42},"audio":["b"]});
        let expected = s.export().unwrap();
        s.compile().unwrap();
        assert!(s.cues[0].motion.is_some());
        assert!(s.cues[2].motion.is_none());
        let actions = Actions::read(&s, &s.cues[1]);
        assert_eq!(actions.audio.unwrap().to_str(), Some("sound.wav"));
        assert!(actions.clear_background);
        assert_eq!(s.export().unwrap(), expected);
    }
}
