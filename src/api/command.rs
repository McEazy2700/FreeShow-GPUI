//! Translate a deliberately limited transport API into the same commands used
//! by the MIDI/OSC inputs. No arbitrary paths, URLs, project mutations, new
//! device connections, recording, program launches, chat or OBS controls.
use super::*;
use freeshow_controls::Action as A;

#[derive(Debug, PartialEq)]
pub(super) enum Command {
    Control(A),
    Group(String),
    Lock(Option<bool>),
    Output(bool, Option<bool>),
    Restore,
}

pub(super) fn text<'a>(data: &'a V, key: &str) -> Result<&'a str> {
    data[key]
        .as_str()
        .filter(|v| !v.trim().is_empty() && v.len() <= 256 && !v.chars().any(char::is_control))
        .ok_or_else(|| anyhow::anyhow!("Missing or invalid {key}"))
}
pub(super) fn project_id(p: &Project) -> &str {
    p.interchange_data
        .as_ref()
        .and_then(|s| s["manifest"]["project"]["id"].as_str())
        .filter(|id| !id.is_empty())
        .unwrap_or("active")
}
pub(super) fn lookup<'a>(p: &'a Project, selected: usize, id: Option<&str>) -> Result<&'a Show> {
    let entry = match id {
        None | Some("active") => p.shows.get(selected),
        Some(key) => p.shows.iter().find(|s| s.key == key),
    };
    entry
        .map(AsRef::as_ref)
        .ok_or_else(|| anyhow::anyhow!("Show unavailable"))
}
fn index(data: &V) -> Result<usize> {
    data["index"]
        .as_u64()
        .and_then(|n| n.checked_sub(1))
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| anyhow::anyhow!("Use a one-based index"))
}
fn toggle(data: &V) -> Result<Option<bool>> {
    data.get("value")
        .map(|v| {
            v.as_bool()
                .ok_or_else(|| anyhow::anyhow!("Expected a boolean value"))
        })
        .transpose()
}
fn seek(data: &V) -> Result<u64> {
    let seconds = data["seconds"]
        .as_f64()
        .filter(|s| (0.0..=604800.0).contains(s))
        .ok_or_else(|| anyhow::anyhow!("Invalid time"))?;
    Ok((seconds * 1000.).round() as u64)
}
fn by_name<'a>(p: &'a Project, name: &str) -> Result<&'a Show> {
    p.shows
        .iter()
        .find(|s| s.name().eq_ignore_ascii_case(name))
        .map(AsRef::as_ref)
        .ok_or_else(|| anyhow::anyhow!("Show unavailable"))
}
pub(super) fn group_target(show: &Show, current: Option<usize>, key: &str) -> Result<A> {
    // FreeShow global groups may occur multiple times in a layout.
    // Continue from the live occurrence and wrap around at most once.
    let start = current
        .and_then(|i| i.checked_add(1))
        .filter(|n| *n < show.cues.len())
        .unwrap_or(0);
    let i = (start..show.cues.len())
        .chain(0..start)
        .find(|&i| {
            let c = &show.cues[i];
            !c.child
                && !c.disabled
                && (show.data["slides"][&c.id]["globalGroup"] == key || c.id == key)
        })
        .ok_or_else(|| anyhow::anyhow!("Group unavailable"))?;
    Ok(A::Cue {
        show: show.key.clone(),
        layout: show.layout().into(),
        slide: show.cues[i].id.clone(),
        index: i,
    })
}
fn named_slide(show: &Show, name: &str) -> Result<usize> {
    let mut ordinal = std::collections::BTreeMap::<String, usize>::new();
    for (i, c) in show.cues.iter().enumerate() {
        if c.child {
            continue;
        }
        let count = ordinal.entry(c.group.to_lowercase()).or_default();
        *count += 1;
        if !c.disabled
            && (c.group.eq_ignore_ascii_case(name)
                || format!("{} {}", c.group, count).eq_ignore_ascii_case(name))
        {
            return Ok(i);
        }
    }
    anyhow::bail!("Slide unavailable")
}

pub(super) fn parse(data: &V, p: &Project, selected: usize) -> Result<Command> {
    let action = text(data, "action")?;
    ensure!(
        data.get("path").is_none()
            && data.get("url").is_none()
            && data.get("callbackUrl").is_none(),
        "Local transport only"
    );
    let id = || text(data, "id");
    let value = || text(data, "value");
    let show_name = || by_name(p, value()?);
    let control = match action {
        "next_slide" => A::Next,
        "previous_slide" => A::Previous,
        "next_group" => A::NextGroup,
        "next_project_item" | "next_project_show" => A::NextShow,
        "previous_project_item" | "previous_project_show" => A::PreviousShow,
        "index_select_project_item" | "index_select_project_show" => {
            let i = index(data)?;
            ensure!(i < p.shows.len(), "Project item unavailable");
            A::ProjectItem(i)
        }
        "name_start_project_item" | "name_select_show" => A::Show {
            key: show_name()?.key.clone(),
            start: action == "name_start_project_item",
        },
        "id_select_show" | "start_show" => {
            let key = if action == "start_show" && data.get("id").is_none() {
                None
            } else {
                Some(id()?)
            };
            A::Show {
                key: lookup(p, selected, key)?.key.clone(),
                start: action == "start_show",
            }
        }
        "name_select_slide" => A::GoTo(named_slide(lookup(p, selected, None)?, value()?)?),
        "id_select_group" => return Ok(Command::Group(id()?.to_owned())),
        "index_select_slide" => {
            let i = index(data)?;
            let show = lookup(
                p,
                selected,
                data.get("showId")
                    .map(|_| text(data, "showId"))
                    .transpose()?,
            )?;
            if data.get("layoutId").is_some() {
                ensure!(
                    text(data, "layoutId")? == show.layout(),
                    "Select the layout in FreeShow first"
                );
            }
            let cue = show
                .cues
                .get(i)
                .filter(|c| !c.disabled)
                .ok_or_else(|| anyhow::anyhow!("Slide unavailable"))?;
            A::Cue {
                show: show.key.clone(),
                layout: show.layout().into(),
                slide: cue.id.clone(),
                index: i,
            }
        }
        "clear_all" => A::ClearAll,
        "clear_slide" => A::ClearSlide,
        "clear_background" => A::ClearBackground,
        "clear_overlays" => A::ClearOverlays,
        "clear_audio" | "stop_audio" => A::ClearAudio,
        "clear_next_timer" => A::ClearNextTimer,
        "clear_drawing" => A::ClearDrawing,
        "restore_output" => return Ok(Command::Restore),
        "index_select_overlay" => A::Overlay(index(data)?),
        "name_select_overlay" => {
            let name = value()?;
            A::Overlay(
                p.overlays
                    .iter()
                    .position(|card| card.name().eq_ignore_ascii_case(name))
                    .ok_or_else(|| anyhow::anyhow!("Overlay unavailable"))?,
            )
        }
        "lock_output" => {
            ensure!(
                data.get("outputId").is_none() || data["outputId"] == "all",
                "Only global locking is supported"
            );
            return Ok(Command::Lock(toggle(data)?));
        }
        "toggle_output_windows" => return Ok(Command::Output(false, toggle(data)?)),
        "toggle_output" => {
            let stage = match id()? {
                "audience" => false,
                "stage" => true,
                _ => anyhow::bail!("Unknown display"),
            };
            return Ok(Command::Output(stage, toggle(data)?));
        }
        "start_timer" if data.get("id").is_none() => A::StartTimer,
        "stop_timers" => A::StopTimers,
        "pause_timers" | "id_start_timer" | "start_timer" | "id_pause_timer" | "id_stop_timer"
        | "name_start_timer" | "name_pause_timer" => A::Timer {
            action: action.into(),
            key: if action == "pause_timers" {
                String::new()
            } else if action.starts_with("name_") {
                value()?.into()
            } else {
                id()?.into()
            },
        },
        "set_next_slide_timer" => A::Countdown(
            data["value"]
                .as_u64()
                .filter(|n| *n <= 86400)
                .ok_or_else(|| anyhow::anyhow!("Invalid delay"))?,
        ),
        "toggle_playing_media" => A::VideoToggle,
        "toggle_media_loop" => A::VideoLoop,
        "toggle_media_mute" => A::VideoMute,
        "video_seekto" => A::VideoSeek(seek(data)?),
        "audio_seekto" => A::AudioSeek(seek(data)?),
        "pause_audio" => A::AudioPause,
        "resume_audio" => A::AudioResume,
        "mute" => A::AudioMute,
        "change_volume" if data["useDB"] != true && data.get("channelId").is_none() => {
            A::AudioVolume(
                data["volume"]
                    .as_f64()
                    .filter(|n| (0.0..=100.0).contains(n))
                    .ok_or_else(|| anyhow::anyhow!("Invalid volume"))?
                    .round() as u8,
            )
        }
        _ => anyhow::bail!("Unsupported API action"),
    };
    Ok(Command::Control(control))
}
impl Desk {
    pub(super) fn dispatch_api(
        &mut self,
        command: Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(self.page != "Edit", "Editor active");
        match command {
            Command::Lock(requested) => {
                let desired = requested.unwrap_or(!self.locked);
                if desired == self.locked {
                    return Ok(());
                }
                ensure!(
                    desired || self.api.owns_lock,
                    "Unlock locally at the operator desk"
                );
                self.execute(Lock, w, cx)?;
                self.api.owns_lock = desired;
            }
            _ if self.locked => anyhow::bail!("Output locked"),
            Command::Output(stage, desired) => {
                let slot = self
                    .outputs
                    .get(stage as usize)
                    .ok_or_else(|| anyhow::anyhow!("Output unavailable"))?;
                if desired != Some(slot.is_some()) {
                    self.execute(ToggleOutput(stage), w, cx)?;
                }
            }
            Command::Group(key) => {
                let live = self.screen.position.as_ref().and_then(|(id, i)| {
                    self.project()
                        .shows
                        .iter()
                        .find(|s| s.key == *id)
                        .map(|s| (s.as_ref(), Some(*i)))
                });
                let (show, index) = live.unwrap_or((self.show(), None));
                self.apply_control(group_target(show, index, &key)?, w, cx)?;
            }
            Command::Control(control) => {
                let previous = if control == A::ClearAll {
                    self.screen.position.as_ref().and_then(|(key, i)| {
                        let show = self.project().shows.iter().find(|s| s.key == *key)?;
                        let cue = show.cues.get(*i)?;
                        Some(A::Cue {
                            show: key.clone(),
                            layout: show.layout().into(),
                            slide: cue.id.clone(),
                            index: *i,
                        })
                    })
                } else {
                    None
                };
                self.apply_control(control, w, cx)?;
                if previous.is_some() {
                    self.api.restore = previous;
                }
            }
            Command::Restore => {
                if self.screen.current.is_none() {
                    let Some(cue) = self.api.restore.take() else {
                        anyhow::bail!("Nothing to restore")
                    };
                    self.apply_control(cue, w, cx)?;
                } else {
                    self.screen.hide_text = false;
                    self.screen.hide_bg = false;
                }
            }
        }
        self.sync(cx);
        Ok(())
    }
}
