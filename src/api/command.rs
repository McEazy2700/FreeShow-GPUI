//! Translate a deliberately limited transport API into the same commands used
//! by the MIDI/OSC inputs. No arbitrary paths, URLs, project deletion, new
//! unreviewed devices, program launches or unrestricted external control.
use super::*;
use freeshow_controls::Action as A;
use freeshow_media::Control as Media;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Track {
    Set(Media),
    Mute(Option<bool>),
    Next(bool),
    Stop,
}

#[derive(Debug, PartialEq)]
pub(super) enum Command {
    Control(A),
    Close,
    Http(emitters::Request),
    Live(live::Live),
    Scripture(V),
    Arrangement(arrangement::Edit),
    Transpose(crate::transpose::Request),
    Content(content::Edit),
    PlaybackStyle(crate::timeline::PlaybackStyle),
    OutputStyle(Option<String>, String),
    Macro(crate::macros::ApiRequest),
    SyncProvider,
    PeerLayout(crate::stage::PeerLayoutRequest),
    StageLayout(Option<String>, String),
    Timeline(crate::timeline::Transport),
    DrawZoom(f32, f32, f32),
    Variable(V),
    Played(Option<bool>),
    Usage(Option<bool>),
    UnmarkAll,
    EditTimer(crate::planning::TimerEdit),
    Group(String),
    Lock(Option<bool>),
    Output(String, Option<bool>),
    Restore,
    Scene(String),
    ClearScene(Option<String>),
    Jump(String),
    Speech(crate::captions::SpeechRequest),
    AudioStream(crate::audio::StreamRequest),
    LiveSource(crate::live::SourceRequest),
    Rtmp(crate::rtmp::Request),
    Icecast(Option<bool>),
    Spotify(crate::spotify::Action),
    Midi(freeshow_controls::MidiRequest),
    Recording(crate::recording::ApiRequest),
    Obs(crate::obs::ApiRequest),
    StartPlayback(crate::audio::PlaybackStart),
    Audio(Option<String>, Track),
    Video(Media),
    TimerSeek(Option<String>, i64, bool),
    Overlay(usize, Option<bool>),
}

pub(super) fn text<'a>(data: &'a V, key: &str) -> Result<&'a str> {
    data[key]
        .as_str()
        .filter(|v| !v.trim().is_empty() && v.len() <= 256 && !v.chars().any(char::is_control))
        .ok_or_else(|| anyhow::anyhow!("Missing or invalid {key}"))
}
pub(super) fn project_id(p: &Project) -> &str {
    if let Some(key) = crate::organization::remote::shelf_id(p) {
        return key;
    }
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
pub(super) fn index(data: &V) -> Result<usize> {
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

pub(super) fn jump(show: &Show, current: usize, action: &str) -> Option<usize> {
    let enabled = |i: usize| show.cues.get(i).is_some_and(|c| !c.disabled);
    let group = show.cues.get(current)?.index;
    let indices = 0..show.cues.len();
    match action {
        "first_slide" => indices.filter(|&i| enabled(i)).next(),
        "last_slide" => indices.rev().find(|&i| enabled(i)),
        "previous_group" => {
            let target = show
                .cues
                .iter()
                .rev()
                .find(|c| !c.disabled && c.index < group)?
                .index;
            show.cues
                .iter()
                .position(|c| !c.disabled && c.index == target)
        }
        "next_group" => show
            .cues
            .iter()
            .position(|c| !c.disabled && c.index > group),
        "random_slide" => {
            let mut choices = indices.filter(|&i| i != current && enabled(i));
            let count = choices.clone().count();
            if count == 0 {
                return enabled(current).then_some(current);
            }
            choices.nth((uuid::Uuid::new_v4().as_u128() % count as u128) as usize)
        }
        _ => None,
    }
}
fn volume(data: &V) -> Result<u8> {
    let v = data["volume"]
        .as_f64()
        .ok_or_else(|| anyhow::anyhow!("Invalid volume"))?;
    let scaled = match data.get("useDB") {
        Some(V::Bool(true)) if (-96.0..=0.).contains(&v) => 100. * 10f64.powf(v / 20.),
        Some(V::Bool(false)) | None if (0.0..=100.).contains(&v) => {
            if v <= 1. {
                v * 100.
            } else {
                v
            }
        }
        _ => anyhow::bail!("Unsupported volume"),
    };
    Ok(scaled.round() as u8)
}
fn audio(data: &V, track: Track) -> Result<Command> {
    let channel = if data.get("channelId").is_some() {
        Some(text(data, "channelId")?)
    } else if data.get("id").is_some() {
        Some(text(data, "id")?)
    } else {
        None
    };
    ensure!(
        matches!(channel, None | Some("main" | "deck_a" | "deck_b")),
        "Unknown audio channel"
    );
    Ok(Command::Audio(channel.map(str::to_owned), track))
}
pub(super) fn parse(data: &V, p: &Project, selected: usize) -> Result<Command> {
    let action = text(data, "action")?;
    if matches!(action, "send_rest_command" | "emit_action") {
        ensure!(
            data.get("path").is_none() && data.get("callbackUrl").is_none(),
            "Unexpected field"
        );
        return Ok(Command::Http(emitters::Request::parse(data)?));
    }
    // Only these commands accept an exact, previously allowed path. Parsing
    // never opens that path. The desk always resolves a local session grant.
    if matches!(
        action,
        "start_playlist"
            | "name_start_playlist"
            | "play_audio"
            | "start_audio_effect"
            | "play_media"
    ) {
        return Ok(Command::StartPlayback(crate::audio::PlaybackStart::parse(
            data,
        )?));
    }
    ensure!(
        data.get("path").is_none()
            && data.get("url").is_none()
            && data.get("callbackUrl").is_none(),
        "Local transport only"
    );
    if action == "close" {
        ensure!(
            data.as_object().is_some_and(|m| m.len() == 1),
            "Unexpected options"
        );
        return Ok(Command::Close);
    }
    let id = || text(data, "id");
    let value = || text(data, "value");
    let show_name = || by_name(p, value()?);
    use crate::timeline::Transport;
    let output = |property: &str| -> Result<Option<String>> {
        // A misspelled outputId must never silently affect every window.
        ensure!(
            data.as_object().is_some_and(|o| o
                .keys()
                .all(|k| matches!(k.as_str(), "action" | "outputId") || k == property)),
            "Unexpected output setting"
        );

        data.get("outputId")
            .map(|_| text(data, "outputId").map(str::to_owned))
            .transpose()
    };
    let control = match action {
        "start_slide_timers"
        | "start_metronome"
        | "id_start_effect"
        | "interaction_start"
        | "interaction_stop"
        | "interaction_next"
        | "interaction_previous" => return Ok(Command::Live(live::Live::parse(data)?)),
        "start_scripture" | "scripture_next" | "scripture_previous" => {
            return Ok(Command::Scripture(data.clone()));
        }
        "change_layout" | "disable_slide" | "add_group" | "rearrange_groups" => {
            return Ok(Command::Arrangement(arrangement::parse(data)?));
        }
        "smart_toggle_stt" => {
            return Ok(Command::Speech(crate::captions::SpeechRequest::parse(
                data,
            )?));
        }
        "start_audio_stream" => {
            return Ok(Command::AudioStream(crate::audio::StreamRequest::parse(
                data,
            )?));
        }
        "start_camera" | "start_screen" | "show_live_source" => {
            return Ok(Command::LiveSource(crate::live::SourceRequest::parse(
                data,
            )?));
        }
        "spotify_play" | "spotify_pause" | "spotify_previous" | "spotify_next"
        | "spotify_fade_out" => return Ok(Command::Spotify(crate::spotify::Action::parse(data)?)),
        "start_webrtc_stream" | "stop_webrtc_stream" | "start_rtmp_stream" | "stop_rtmp_stream" => {
            return Ok(Command::Rtmp(crate::rtmp::Request::parse(data)?));
        }
        "toggle_icecast" => {
            ensure!(
                data.as_object()
                    .is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "action" | "value"))),
                "Review Icecast on the desk"
            );
            let requested = match data.get("value") {
                None => None,
                Some(V::Bool(value)) => Some(*value),
                Some(V::String(value)) if matches!(value.as_str(), "true" | "false") => {
                    Some(value == "true")
                }
                _ => anyhow::bail!("Invalid Icecast toggle"),
            };
            return Ok(Command::Icecast(requested));
        }
        "send_midi" => return Ok(Command::Midi(freeshow_controls::MidiRequest::parse(data)?)),
        "start_output_recording"
        | "stop_output_recording"
        | "start_microphone"
        | "stop_microphone"
        | "toggle_audio_recording" => {
            return Ok(Command::Recording(crate::recording::ApiRequest::parse(
                data,
            )?));
        }
        "obs_set_scene"
        | "obs_start_livestream"
        | "obs_stop_livestream"
        | "obs_start_recording"
        | "obs_stop_recording" => {
            return Ok(Command::Obs(crate::obs::ApiRequest::parse(data)?));
        }
        "set_plain_text" | "set_show" | "create_show" | "set_template" => {
            return Ok(Command::Content(content::parse(data)?));
        }
        "transpose_show_up" | "transpose_show_down" => {
            return Ok(Command::Transpose(crate::transpose::Request::parse(data)?));
        }
        "change_transition" | "change_slide_timeline_speed" => {
            return Ok(Command::PlaybackStyle(
                crate::timeline::PlaybackStyle::parse(data)?,
            ));
        }
        "change_output_style" | "id_select_output_style" => {
            let legacy = action == "id_select_output_style";
            let target = output(if legacy { "id" } else { "styleId" })?;
            let style = if legacy {
                id()?
            } else {
                match data.get("styleId") {
                    None => "original",
                    Some(V::String(s)) if s.is_empty() => "original",
                    _ => text(data, "styleId")?,
                }
            };
            return Ok(Command::OutputStyle(target, style.to_owned()));
        }
        "run_action" | "name_run_action" | "toggle_action" => {
            return Ok(Command::Macro(
                crate::macros::ApiRequest::parse(data)?.resolve(p)?,
            ));
        }
        "sync_content_provider" => {
            ensure!(
                data.as_object().is_some_and(|o| o.len() == 1),
                "Refresh only the locally approved service"
            );
            return Ok(Command::SyncProvider);
        }
        "id_select_stage_layout" => {
            return Ok(Command::PeerLayout(crate::stage::PeerLayoutRequest::parse(
                data,
            )?));
        }
        "change_stage_output_layout" => {
            return Ok(Command::StageLayout(
                output("stageLayoutId")?,
                text(data, "stageLayoutId")?.to_owned(),
            ));
        }
        "start_timeline" => return Ok(Command::Timeline(Transport::Play)),
        "pause_timeline" => return Ok(Command::Timeline(Transport::Pause)),
        "stop_timeline" => return Ok(Command::Timeline(Transport::Stop)),
        "set_timeline_time" => {
            let pos = seek(data)?;
            ensure!(pos <= 86_400_000, "Time exceeds one day");
            return Ok(Command::Timeline(Transport::Seek(pos)));
        }
        "change_draw_zoom" => {
            let number = |key: &str, default: f64| -> Result<f64> {
                data.get(key).map_or(Ok(default), |v| {
                    v.as_f64()
                        .ok_or_else(|| anyhow::anyhow!("Invalid zoom setting"))
                })
            };
            let (size, x, y) = (number("size", 100.)?, number("x", 50.)?, number("y", 50.)?);
            ensure!(
                size == 100. || (110.0..=400.).contains(&size),
                "Unsupported zoom"
            );
            ensure!(
                (0.0..=100.).contains(&x) && (0.0..=100.).contains(&y),
                "Invalid focus"
            );
            return Ok(Command::DrawZoom(size as f32, x as f32, y as f32));
        }
        "mark_active_as_played" => return Ok(Command::Played(toggle(data)?)),
        "toggle_log_song_usage" => return Ok(Command::Usage(crate::usage::parse_toggle(data)?)),
        "unmark_all_as_played" => return Ok(Command::UnmarkAll),
        "change_variable" => return Ok(Command::Variable(data.clone())),
        "edit_timer" => return Ok(Command::EditTimer(crate::planning::TimerEdit::parse(data)?)),
        "next_slide" => A::Next,
        "previous_slide" => A::Previous,
        "first_slide" | "last_slide" | "random_slide" | "previous_group" | "next_group" => {
            return Ok(Command::Jump(action.into()));
        }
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
        "index_select_slide" | "id_select_slide" => {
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
            let i = if action == "id_select_slide" {
                let sid = if data.get("slideId").is_some() {
                    text(data, "slideId")?
                } else {
                    id()?
                };
                show.cues
                    .iter()
                    .position(|c| c.id == sid && !c.disabled)
                    .ok_or_else(|| anyhow::anyhow!("Slide unavailable"))?
            } else {
                index(data)?
            };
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
        "clear_audio" => A::ClearAudio,
        "stop_audio" if data.get("channelId").is_some() || data.get("id").is_some() => {
            return audio(data, Track::Stop);
        }
        "stop_audio" => A::ClearAudio,
        "clear_next_timer" => A::ClearNextTimer,
        "clear_drawing" => A::ClearDrawing,
        "start_scene" => return Ok(Command::Scene(id()?.to_owned())),
        "clear_scene" => {
            let target = data
                .get("id")
                .map(|_| id().map(str::to_owned))
                .transpose()?;
            return Ok(Command::ClearScene(target));
        }
        "restore_output" => return Ok(Command::Restore),
        "id_select_overlay" | "clear_overlay" | "index_select_overlay" | "name_select_overlay" => {
            let target = match action {
                "index_select_overlay" => {
                    ensure!(
                        p.overlays.len() <= 512,
                        "Use the overlay ID for large collections"
                    );
                    let mut order = (0..p.overlays.len()).collect::<Vec<_>>();
                    order.sort_by_cached_key(|&i| {
                        let name = p.overlays[i].name();
                        name[..name.floor_char_boundary(256.min(name.len()))].to_lowercase()
                    });
                    order.get(index(data)?).copied()
                }
                "name_select_overlay" => {
                    let name = value()?;
                    p.overlays
                        .iter()
                        .position(|card| card.name().eq_ignore_ascii_case(name))
                }
                _ => {
                    let key = id()?;
                    p.overlays.iter().position(|card| card.api_id() == key)
                }
            }
            .ok_or_else(|| anyhow::anyhow!("Overlay unavailable"))?;
            let show = if action == "clear_overlay" {
                Some(false)
            } else if action == "name_select_overlay" {
                None
            } else {
                toggle(data)?
            };
            return Ok(Command::Overlay(target, show));
        }
        "lock_output" => {
            ensure!(
                data.get("outputId").is_none() || data["outputId"] == "all",
                "Only global locking is supported"
            );
            return Ok(Command::Lock(toggle(data)?));
        }
        "toggle_output_windows" => return Ok(Command::Output("audience".into(), toggle(data)?)),
        "toggle_output" => return Ok(Command::Output(id()?.to_owned(), toggle(data)?)),
        "timer_seekto" | "timer_seek_add" => {
            let seconds = data["seconds"]
                .as_i64()
                .filter(|n| (-604800..=604800).contains(n))
                .ok_or_else(|| anyhow::anyhow!("Invalid timer position"))?;
            let key = data
                .get("id")
                .map(|_| id().map(str::to_owned))
                .transpose()?;
            return Ok(Command::TimerSeek(key, seconds, action == "timer_seek_add"));
        }
        "start_timer" if data.get("id").is_none() => A::StartTimer,
        "stop_timers" => A::StopTimers,
        "pause_timers" | "id_start_timer" | "start_timer" | "id_pause_timer" | "id_stop_timer"
        | "name_start_timer" | "name_pause_timer" | "name_stop_timer" => A::Timer {
            action: action.into(),
            key: if action == "pause_timers" {
                String::new()
            } else if action.starts_with("name_") {
                value()?.into()
            } else {
                id()?.into()
            },
        },
        "set_next_slide_timer" if data["scope"] == "live" => {
            ensure!(
                data.as_object().is_some_and(|o| o
                    .keys()
                    .all(|k| matches!(k.as_str(), "action" | "scope" | "value"))),
                "Unexpected live countdown option"
            );
            A::Countdown(arrangement::advance_seconds(data)?)
        }
        "set_next_slide_timer" => return Ok(Command::Arrangement(arrangement::parse(data)?)),
        "toggle_playing_media" => A::VideoToggle,
        "pause_video" | "resume_video" => {
            return Ok(Command::Video(Media::Pause(action == "pause_video")));
        }
        "toggle_media_loop" => {
            if let Some(v) = toggle(data)? {
                return Ok(Command::Video(Media::Repeat(v)));
            } else {
                A::VideoLoop
            }
        }
        "toggle_media_mute" => {
            if let Some(v) = toggle(data)? {
                return Ok(Command::Video(Media::Mute(v)));
            } else {
                A::VideoMute
            }
        }
        "video_seekto" => A::VideoSeek(seek(data)?),
        "audio_seekto" => return audio(data, Track::Set(Media::Seek(seek(data)?))),
        "pause_audio" | "resume_audio" => {
            return audio(data, Track::Set(Media::Pause(action == "pause_audio")));
        }
        "mute" => return audio(data, Track::Mute(toggle(data)?)),
        "change_volume" => return audio(data, Track::Set(Media::Volume(volume(data)?))),
        "playlist_next" | "playlist_previous" => {
            return audio(data, Track::Next(action == "playlist_previous"));
        }
        _ => anyhow::bail!("Unsupported API action"),
    };
    Ok(Command::Control(control))
}
impl Desk {
    pub(crate) fn remote_jump(&mut self, action: &str, cx: &mut Context<Self>) {
        if !self.locked
            && self.page != "Edit"
            && let Some(i) = jump(self.show(), self.selection.cue, action)
        {
            self.take(i, cx)
        }
    }
    pub(super) fn dispatch_api(
        &mut self,
        command: Command,
        queued: Option<Instant>,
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
            Command::Close => {
                ensure!(
                    self.api_running() && queued.is_some(),
                    "Live request required"
                );
                self.api.close.ask(Instant::now())?;
                cx.notify();
            }
            Command::Http(request) => self.emit_reviewed(request, queued, cx)?,
            Command::Live(live) => self.api_live(live)?,
            Command::Scripture(data) => self.api_scripture(&data, w, cx)?,
            Command::Arrangement(edit) => self.api_arrangement(edit, w, cx)?,
            Command::Transpose(edit) => self.api_transpose(edit, w, cx)?,
            Command::Content(edit) => self.api_content(edit, w, cx)?,
            Command::PlaybackStyle(setting) => self.api_playback_style(setting, w, cx)?,
            Command::OutputStyle(output, style) => {
                self.api_apply_style(output.as_deref(), &style, cx)?
            }
            Command::Macro(request) => self.api_macro(request, queued, cx)?,
            Command::SyncProvider => self.api_sync_provider(queued, w, cx)?,
            Command::PeerLayout(request) => self.api_select_peer_layout(request, queued)?,
            Command::StageLayout(output, layout) => {
                self.api_stage_layout(output.as_deref(), &layout)?
            }
            Command::Timeline(request) => self.api_timeline(request, w, cx)?,
            Command::DrawZoom(size, x, y) => self.api_draw_zoom(size, x, y, w, cx)?,
            Command::Variable(data) => self.api_change_variable(&data)?,
            Command::Played(value) => self.mark_active_as_played(value, w, cx)?,
            Command::Usage(state) => self.toggle_api_usage(state)?,
            Command::UnmarkAll => self.unmark_all_as_played(w, cx)?,
            Command::EditTimer(edit) => self.api_edit_timer(edit, w, cx)?,
            Command::Scene(key) => self.api_take_scene(&key, w, cx)?,
            Command::ClearScene(id) => {
                let output = if let Some(id) = id {
                    Some(
                        self.displays
                            .scene_targets()
                            .find(|(i, _, key)| {
                                key == &Some(id.as_str()) || (*i == 0 && id == "audience")
                            })
                            .map(|(i, _, _)| i)
                            .ok_or_else(|| anyhow::anyhow!("Unknown audience output"))?,
                    )
                } else {
                    None
                };
                self.scene_action(crate::scenes::Action::Clear(output), w, cx)?;
            }
            Command::Overlay(i, desired) => {
                let card = &self.project().overlays[i];
                let active = self
                    .screen
                    .overlay_layers
                    .api_ids()
                    .any(|id| id == card.api_id());
                if desired != Some(active) {
                    ensure!(!active || !card.api_locked(), "Overlay is locked");
                    self.toggle_overlay(i)?;
                }
            }
            Command::Jump(action) => {
                let i = jump(self.show(), self.selection.cue, &action)
                    .ok_or_else(|| anyhow::anyhow!("No enabled slide"))?;
                self.execute(Take(i), w, cx)?;
            }
            Command::TimerSeek(id, seconds, relative) => {
                self.planner
                    .api_seek_timer(&mut self.screen, id.as_deref(), seconds, relative)?
            }
            Command::Video(c) => self.execute(Playback(true, c), w, cx)?,
            Command::Speech(request) => self.api_speech(
                request,
                queued.ok_or_else(|| anyhow::anyhow!("Use a live local API connection"))?,
            )?,
            Command::AudioStream(request) => self.api_stream(
                request,
                queued.ok_or_else(|| anyhow::anyhow!("Use a live local API connection"))?,
                cx,
            )?,
            Command::LiveSource(request) => self.api_source(
                request,
                queued.ok_or_else(|| anyhow::anyhow!("Use a live local API connection"))?,
                cx,
            )?,
            Command::Rtmp(request) => self.api_rtmp(
                request,
                queued.ok_or_else(|| anyhow::anyhow!("Use a live local API connection"))?,
                cx,
            )?,
            Command::Icecast(requested) => self.api_icecast(
                requested,
                queued.ok_or_else(|| anyhow::anyhow!("Use a live local API connection"))?,
            )?,
            Command::Spotify(action) => self.api_spotify(
                action,
                queued.ok_or_else(|| anyhow::anyhow!("Use a live local API connection"))?,
                cx,
            )?,
            Command::Midi(request) => self.api_send_midi(
                request,
                queued.ok_or_else(|| anyhow::anyhow!("Use a live local API connection"))?,
                cx,
            )?,
            Command::Recording(request) => self.api_recording(
                request,
                queued.ok_or_else(|| anyhow::anyhow!("Use a live local API connection"))?,
                cx,
            )?,
            Command::Obs(request) => self.api_obs_request(request)?,
            Command::StartPlayback(request) => self.api_start_playback(request, cx)?,
            Command::Audio(channel, track) => {
                let deck = self.api_audio_channel(channel.as_deref())?;
                if matches!(track, Track::Next(_)) {
                    ensure!(channel.as_deref() != Some("main"), "Choose a playlist deck");
                    self.api_deck(deck, track)?;
                } else if let Some(i) = deck {
                    self.api_deck(Some(i), track)?;
                } else {
                    let cmd = match track {
                        Track::Stop => {
                            self.player.0 = None;
                            None
                        }
                        Track::Set(c) => Some(c),
                        Track::Mute(value) => self
                            .player
                            .0
                            .as_ref()
                            .map(|p| Media::Mute(value.unwrap_or(!p.status().muted))),
                        Track::Next(_) => None,
                    };
                    if let Some(c) = cmd {
                        self.execute(Playback(false, c), w, cx)?;
                    }
                }
            }
            Command::Output(id, desired) => {
                let (i, enabled) = self.displays.route_state(&id)?;
                if desired != Some(enabled) {
                    self.execute(Outputs(crate::displays::Action::Toggle(i)), w, cx)?;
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
