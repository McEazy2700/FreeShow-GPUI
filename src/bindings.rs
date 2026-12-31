//! Edit the selected layout occurrence without changing its repeated siblings.
//! If an imported media ID is shared, copy the asset before changing its modes.
use crate::show::{Cue, Project, Show, id, local_file};
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};

#[derive(Debug, Clone, Copy)]
pub enum Binding {
    Video(usize, bool),
    Audio(Option<usize>),
    Muted,
    Loop,
    Advance,
}
fn options<'a>(show: &'a mut Show, cue: &Cue) -> &'a mut V {
    let entry = &mut show.order()[cue.index];
    if cue.child {
        &mut entry["children"][&cue.id]
    } else {
        entry
    }
}
pub fn assign(s: &mut Show, cue: &Cue, project: &Project, command: Binding) -> Result<()> {
    let is_audio = matches!(command, Binding::Audio(_));
    let field = if is_audio { "audio" } else { "background" };
    let data = match command {
        Binding::Video(i, background) => {
            let p = project
                .media
                .get(i)
                .context("This clip is no longer available")?;
            ensure!(
                local_file(p) && crate::video::video(p),
                "Choose a local video"
            );
            json!({"type":"video","name":p.file_stem().unwrap_or_default().to_string_lossy(),"path":p,
                "videoType":if background{"background"}else{"foreground"},"loop":background,"muted":background})
        }
        Binding::Audio(None) => {
            options(s, cue)[field] = json!([]);
            return Ok(());
        }
        Binding::Audio(Some(i)) => {
            let path = project.audio.get(i).context("Track unavailable")?;
            ensure!(local_file(path), "Choose a local track");
            json!({"type":"audio","name":path.file_stem().unwrap_or_default().to_string_lossy(),"path":path})
        }
        Binding::Muted | Binding::Loop => {
            let clip = cue.motion.as_ref().context("No video attached")?;
            let mut data=s.options(cue)[field].as_str().and_then(|key|s.data["media"].get(key)).filter(|d|d.is_object()).cloned()
                .unwrap_or_else(||json!({"type":"video","path":clip.path,"loop":clip.repeat,"muted":clip.muted,"videoType":"background"}));
            if matches!(command, Binding::Muted) {
                data["muted"] = json!(!clip.muted);
            } else {
                data["loop"] = json!(!clip.repeat);
            }
            data
        }
        Binding::Advance => {
            let actions = &mut options(s, cue)["actions"];
            ensure!(
                actions.is_null() || actions.is_object(),
                "Unknown slide action format"
            );
            let mut enabled = actions["nextAfterMedia"] == true;
            // Keep unrelated triggers and action parameters untouched.
            for a in actions["slideActions"].as_array_mut().into_iter().flatten() {
                if a["enabled"] == false {
                    continue;
                }
                if let Some(triggers) = a.get_mut("triggers").and_then(V::as_array_mut) {
                    let before = triggers.len();
                    triggers.retain(|v| {
                        v.as_str().and_then(|s| s.split(':').next()) != Some("next_after_media")
                    });
                    enabled |= before != triggers.len();
                }
            }
            actions["nextAfterMedia"] = json!(!enabled);
            return Ok(());
        }
    };
    if s.data["media"].is_null() {
        s.data["media"] = json!({});
    }
    let records = s.data["media"]
        .as_object_mut()
        .context("Invalid media library")?;
    let key = if let Some((key, _)) = records.iter().find(|(_, v)| **v == data) {
        key.clone()
    } else {
        let key = id();
        records.insert(key.clone(), data);
        key
    };
    options(s, cue)[field] = if is_audio { json!([key]) } else { json!(key) };
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Actions;
    #[test]
    fn shared_asset_is_detached_before_changing_loop_and_mute() {
        let mut project = Project::empty();
        project.media.push("demo.mp4".into());
        let mut s = Show::new("Demo", &[("Start", "")]);
        let first = s.cues[0].clone();
        assign(&mut s, &first, &project, Binding::Video(0, true)).unwrap();
        let original = s.order()[0].clone();
        s.order().push(original);
        s.compile().unwrap();
        for command in [Binding::Loop, Binding::Muted] {
            let second = s.cues[1].clone();
            assign(&mut s, &second, &project, command).unwrap();
            s.compile().unwrap();
        }
        let a = s.cues[0].motion.as_ref().unwrap();
        let b = s.cues[1].motion.as_ref().unwrap();
        assert!(a.repeat && a.muted && !b.repeat && !b.muted);
    }
    #[test]
    fn audio_and_advance_on_child_preserve_other_actions() {
        let mut project = Project::empty();
        project.audio.push("demo.wav".into());
        let mut s = Show::new("Order", &[("A", "a"), ("B", "b")]);
        let (parent, child) = (s.cues[0].id.clone(), s.cues[1].id.clone());
        s.data["slides"][parent]["children"] = json!([child]);
        s.order()[0]["children"][&child]["actions"] =
            json!({"slideActions":[{"triggers":["next_after_media:0","clear_overlays"]}]});
        s.compile().unwrap();
        let c = s.cues[1].clone();
        assign(&mut s, &c, &project, Binding::Audio(Some(0))).unwrap();
        assign(&mut s, &c, &project, Binding::Advance).unwrap();
        let a = Actions::read(&s, &c);
        assert!(!a.next_after_media && a.clear_overlays && a.audio.is_some());
        assert!(Actions::read(&s, &s.cues[0]).audio.is_none());
        assign(&mut s, &c, &project, Binding::Audio(None)).unwrap();
        assert!(Actions::read(&s, &c).audio.is_none());
    }
}
