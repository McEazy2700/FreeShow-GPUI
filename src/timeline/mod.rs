//! The native timeline uses the existing show/project JSON, output and undo
//! paths. No timer is scheduled until the operator starts play or recording.
use super::*;
use freeshow_media::Control as MediaControl;
mod commands;
mod curve;
mod edit;
mod live;
mod panel;
#[path = "../api/transition.rs"]
mod playback;
pub(crate) use live::Live;
pub(crate) use playback::{Defaults, PlaybackStyle, Rate};
mod sequence;
mod transport;
pub(crate) use transport::Transport;
mod style;
#[path = "../timecode/mod.rs"]
mod timecode;
use sequence::{Operation, Plan, Scope, actions, at, clock, parse};
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy)]
enum Button {
    Scope(Scope),
    Play,
    Stop,
    Record,
    Step(i32),
    Seek,
    Jump(u64),
    Zoom(bool),
    Rate(i16),
    Add(&'static str),
    MoveTo(usize),
    Remove(usize),
    Duplicate(usize),
    Loop,
    Fill,
    More,
    ClipDuration(usize),
    Curve(usize),
    SaveCurve,
    CloseCurve,
    Preset(bool),
    Value(usize),
}
pub(super) struct Sequencer {
    timecode: timecode::Bridge,
    scope: Scope,
    pub(crate) defaults: Defaults,
    time: Field,
    target: Field,
    amount: Field,
    curve: Option<curve::Draft>,
    more: bool,
    sample: Option<edit::Sample>,
    span: u64,
    pos: u64,
    origin: Option<(Instant, u64)>,
    recording: bool,
    recorded: usize,
    recorded_row: Option<String>,
    plan: Option<Plan>,
    pub(super) dispatching: bool,
    task: bool,
    handles: [bool; 2],
    media_end: [Option<u64>; 2],
}
impl Sequencer {
    pub(crate) fn project_api_idle(&self) -> bool {
        self.origin.is_none()
            && self.plan.is_none()
            && !self.recording
            && !self.dispatching
            && !self.timecode.receiving()
            && self.handles == [false; 2]
    }

    pub(super) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            timecode: timecode::Bridge::new(w, cx),
            scope: Scope::Show,
            defaults: Default::default(),
            time: field("00:00:00;00", "Time", 1, w, cx),
            target: field("1", "Number", 1, w, cx),
            amount: field("5", "Value", 1, w, cx),
            curve: None,
            more: false,
            sample: None,
            span: 30_000,
            pos: 0,
            origin: None,
            recording: false,
            recorded: 0,
            recorded_row: None,
            plan: None,
            dispatching: false,
            task: false,
            handles: [false; 2],
            media_end: [None; 2],
        }
    }
    fn elapsed(&self) -> u64 {
        self.elapsed_at(Instant::now())
    }
    fn elapsed_at(&self, now: Instant) -> u64 {
        if self.timecode.receiving() {
            return self.pos;
        }
        self.origin.map_or(self.pos, |(at, pos)| {
            let elapsed = now.saturating_duration_since(at);
            if self.scope == Scope::Slide
                && let Some(plan) = &self.plan
            {
                return self
                    .defaults
                    .speed
                    .advance(pos as f64, elapsed, plan.end, plan.looping)
                    as u64;
            }
            pos.saturating_add(elapsed.as_millis() as u64)
                .min(sequence::MAX)
        })
    }
    fn set_time(&self, new: u64, w: &mut Window, cx: &mut Context<Desk>) {
        self.time.update(cx, |f, cx| f.set_value(clock(new), w, cx));
    }
}
impl Desk {
    fn track(&self) -> &V {
        self.timeline
            .scope
            .raw(self.project(), self.selection.show, self.selection.cue)
    }
    fn update_timeline(
        &mut self,
        checkpoint: bool,
        edit: impl FnOnce(&mut Vec<V>) -> Result<()>,
    ) -> Result<()> {
        let mut t = self.track().clone();
        ensure!(t.is_null() || t.is_object(), "Invalid timeline data");
        if t["actions"].is_null() {
            t["actions"] = json!([]);
        }
        let list = t["actions"]
            .as_array_mut()
            .ok_or_else(|| anyhow::anyhow!("Invalid timeline actions"))?;
        edit(list)?;
        list.sort_by_key(at);
        self.save_track(t, checkpoint)
    }
    fn save_track(&mut self, t: V, checkpoint: bool) -> Result<()> {
        let mut project = self.project().clone();
        self.timeline
            .scope
            .write(&mut project, self.selection.show, self.selection.cue, t)?;
        if checkpoint {
            self.checkpoint();
        }
        self.selection.project = project;
        self.writer.enqueue(self.project());
        Ok(())
    }
    pub(super) fn timeline_capture(&mut self, n: usize, cx: &mut Context<Self>) {
        if self.timeline.plan.is_some() && !self.timeline.dispatching {
            self.cancel_timeline(cx);
            return;
        }
        if !self.timeline.recording
            || self.timeline.dispatching
            || self.timeline.scope != Scope::Show
        {
            return;
        }
        let time = if self.timeline.recorded == 0 {
            self.timeline.pos
        } else {
            self.timeline.elapsed()
        };
        let mut row = sequence::slide(self.show(), n, time);
        if let Some(line) = self.timeline_reveal_step(n) {
            edit::set_line(&mut row, line);
        }
        let recorded_row = row["id"].as_str().map(str::to_owned);
        if let Err(e) = self.update_timeline(self.timeline.recorded == 0, |list| {
            list.push(row);
            Ok(())
        }) {
            self.timeline.recording = false;
            self.timeline.origin = None;
            self.status = e.to_string();
        } else {
            self.timeline.recorded += 1;
            self.timeline.recorded_row = recorded_row;
        }
    }
    fn timeline_reveal_step(&self, n: usize) -> Option<usize> {
        let (show, cue) = self.screen.position.as_ref()?;
        if show != &self.show().key || *cue != n {
            return None;
        }
        self.screen.reveal.as_ref().map(|r| r.progress().0)
    }
    pub(super) fn timeline_capture_reveal(&mut self, previous_take: bool, cx: &mut Context<Self>) {
        if self.timeline.dispatching || self.timeline.scope != Scope::Show {
            return;
        }
        if !previous_take {
            // A manual reveal also interrupts ordinary timeline playback.
            self.timeline_capture(self.selection.cue, cx);
            return;
        }
        if !self.timeline.recording {
            return;
        }
        // Backing up into the preceding slide takes its final reveal. The
        // take has just been recorded. Amend that row, even when an older
        // event already occupies the exact same millisecond.
        let Some(id) = self.timeline.recorded_row.take() else {
            return;
        };
        let Some(line) = self.timeline_reveal_step(self.selection.cue) else {
            return;
        };
        if let Err(e) = self.update_timeline(false, |rows| edit::set_recorded_line(rows, &id, line))
        {
            self.timeline.recording = false;
            self.timeline.origin = None;
            self.status = e.to_string();
        }
    }
    pub(super) fn cancel_timeline(&mut self, cx: &mut Context<Self>) {
        let t = &mut self.timeline;
        t.origin = None;
        t.plan = None;
        t.pos = 0;
        t.recording = false;
        t.recorded_row = None;
        t.timecode.close();
        self.stop_timeline_media(cx);
    }
    fn stop_timeline_media(&mut self, cx: &mut Context<Self>) {
        let t = &mut self.timeline;
        if t.handles[0] {
            self.player.0 = None;
        }
        let video = t.handles[1];
        t.handles = [false; 2];
        t.media_end = [None; 2];
        if video {
            self.stop_motion(cx);
        }
    }
    fn new_event(&self, kind: &str, cx: &App) -> Result<V> {
        let time = parse(&value(&self.timeline.time, cx))?;
        let targets = value(&self.timeline.target, cx);
        if kind == "slide" {
            return edit::slide_event(self.show(), &targets, time);
        }
        if style::PROPERTIES.contains(&kind) {
            return edit::keyframe(
                self.cue(),
                kind,
                &targets,
                &value(&self.timeline.amount, cx),
                time,
            );
        }
        let n = if matches!(
            kind,
            "show"
                | "audio"
                | "video"
                | "id_start_timer"
                | "id_stop_timer"
                | "id_pause_timer"
                | "id_select_overlay"
                | "clear_overlay"
        ) {
            targets
                .trim()
                .parse::<usize>()?
                .checked_sub(1)
                .ok_or_else(|| anyhow::anyhow!("Numbers start at 1"))?
        } else {
            0
        };
        let mut row = json!({"id":id(),"name":kind,"time":time,"type":kind});
        match kind {
            "show" => {
                let doc = self
                    .project()
                    .shows
                    .get(n)
                    .ok_or_else(|| anyhow::anyhow!("Choose a show number"))?;
                row["name"] = json!(doc.name());
                row["data"] = json!({"id":doc.key,"layoutId":doc.layout()});
            }
            "audio" | "video" => {
                let list = if kind == "audio" {
                    &self.project().audio
                } else {
                    &self.project().media
                };
                let path = list
                    .get(n)
                    .ok_or_else(|| anyhow::anyhow!("Import media and choose its number"))?;
                ensure!(kind == "audio" || video::video(path), "Choose a video file");
                row["name"] = json!(path.file_name().unwrap_or_default().to_string_lossy());
                row["data"] = json!({"path":path});
            }
            action => self.timeline_action(&mut row, action, n)?,
        }
        Ok(row)
    }
    fn timeline_button(&mut self, b: Button, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        if let Button::Rate(percent) = b {
            return self.api_playback_style(
                PlaybackStyle::Speed(Rate::checked(f64::from(percent) / 100.)?),
                w,
                cx,
            );
        }
        if matches!(b, Button::More) {
            self.timeline.more = !self.timeline.more;
            return Ok(());
        }
        if let Button::Zoom(inward) = b {
            self.timeline.span = if inward {
                self.timeline.span / 2
            } else {
                self.timeline.span * 2
            }
            .clamp(1000, sequence::MAX);
            return Ok(());
        }
        if matches!(b, Button::Scope(_) | Button::Stop) {
            self.cancel_timeline(cx);
            if let Button::Scope(scope) = b {
                self.timeline.scope = scope;
            }
            self.timeline.set_time(0, w, cx);
            self.timeline.curve = None;
            self.sample_keyframes();
            return Ok(());
        }
        ensure!(
            !self.timeline.timecode.armed()
                || matches!(b, Button::Play) && !self.timeline.timecode.receiving(),
            "Disarm external timecode first"
        );
        if let Button::Step(delta) = b {
            ensure!(
                self.timeline.origin.is_none() || self.timeline.recording,
                "Pause playback first"
            );
            self.step(delta, cx);
            self.timeline.target.update(cx, |f, cx| {
                f.set_value((self.selection.cue + 1).to_string(), w, cx)
            });
            return Ok(());
        }
        if matches!(b, Button::Play | Button::Record) {
            ensure!(!self.locked && self.page == "Timeline", "Output is locked");
            if self.timeline.origin.is_some() {
                self.timeline.pos = self.timeline.elapsed();
                self.timeline.origin = None;
                self.timeline.recording = false;
                self.timeline.set_time(self.timeline.pos, w, cx);
                self.timeline.timecode.send(None)?;
                self.timeline_media(true)?;
                return Ok(());
            }
            let offset = self.timeline.pos;
            if matches!(b, Button::Record) {
                ensure!(self.timeline.scope == Scope::Show, "Select a show timeline");
                self.cancel_timeline(cx);
                self.timeline.pos = offset;
                ensure!(!self.cue().disabled, "Select an enabled slide");
                self.timeline.recording = true;
                self.timeline.recorded = 0;
                self.timeline.origin = Some((Instant::now(), offset));
                self.timeline_capture(self.selection.cue, cx);
            } else {
                if self.timeline.plan.is_none() {
                    let mut plan = Plan::build(
                        self.project(),
                        self.selection.show,
                        self.selection.cue,
                        self.timeline.scope,
                    )?;
                    if self.timeline.pos > plan.end {
                        self.timeline.pos = 0;
                    }
                    if self.timeline.scope == Scope::Slide
                        && self.timeline.pos == 0
                        && self.timeline.defaults.speed.0 < 0.
                    {
                        self.timeline.pos = plan.end;
                    }
                    let active = plan.seek(self.timeline.pos);
                    if self.timeline.scope == Scope::Slide {
                        ensure!(!self.cue().disabled, "Select an enabled slide");
                        self.take(self.selection.cue, cx);
                    }
                    for i in active {
                        self.fire(&plan.events[i], self.timeline.pos, w, cx)?;
                    }
                    self.timeline.plan = Some(plan);
                } else {
                    self.timeline_media(false)?;
                }
                self.timeline.origin = Some((Instant::now(), self.timeline.pos));
            }
            self.screen.advance = None;
            self.advance_on_end = false;
            self.start_timeline_task(w, cx);
            return self.timeline_tick(w, cx);
        }
        ensure!(self.timeline.origin.is_none(), "Pause the timeline to edit");
        if let Button::Preset(linear) = b {
            if let Some(curve) = self.timeline.curve.as_mut() {
                curve.preset(linear);
            }
            return Ok(());
        }
        if matches!(b, Button::CloseCurve) {
            self.timeline.curve = None;
            return Ok(());
        }
        let pos = self.timeline.pos;
        self.cancel_timeline(cx);
        self.timeline.pos = pos;
        match b {
            Button::Seek | Button::Jump(_) => {
                let pos = if let Button::Jump(t) = b {
                    t.min(sequence::MAX)
                } else {
                    parse(&value(&self.timeline.time, cx))?
                };
                self.timeline.pos = pos;
                self.timeline.set_time(pos, w, cx);
            }
            Button::Loop => {
                let mut data = self.track().clone();
                ensure!(data.is_null() || data.is_object(), "Invalid timeline");
                data["loop"] = json!(data["loop"] != true);
                self.save_track(data, true)?;
            }
            Button::Add(kind) => {
                let event = self.new_event(kind, cx)?;
                let time = at(&event);
                self.update_timeline(true, |rows| edit::insert(rows, event))?;
                if self.timeline.scope == Scope::Slide {
                    self.timeline.pos = time;
                }
            }
            Button::Curve(i) => {
                let draft = curve::Draft::new(self, i)?;
                self.timeline.pos = draft.start;
                self.timeline.curve = Some(draft);
                self.timeline.set_time(self.timeline.pos, w, cx);
            }
            Button::SaveCurve => {
                let draft = self
                    .timeline
                    .curve
                    .as_ref()
                    .filter(|c| c.current(self))
                    .ok_or_else(|| anyhow::anyhow!("Select the segment again"))?
                    .clone();
                self.update_timeline(true, |rows| draft.apply(rows))?;
                self.timeline.curve = None;
            }
            Button::ClipDuration(i) => {
                let ms = parse(&value(&self.timeline.amount, cx))?;
                self.update_timeline(true, |rows| {
                    edit::clip_duration(
                        rows.get_mut(i)
                            .ok_or_else(|| anyhow::anyhow!("Clip unavailable"))?,
                        ms,
                    )
                })?;
            }
            Button::Value(i) => {
                let input = value(&self.timeline.amount, cx);
                self.update_timeline(true, |rows| {
                    let row = rows
                        .get_mut(i)
                        .ok_or_else(|| anyhow::anyhow!("Keyframe unavailable"))?;
                    ensure!(row["type"] == "style", "Select a keyframe");
                    let amount = edit::amount(string(&row["data"]["key"]), &input)?;
                    row["data"]["value"] = json!(amount);
                    Ok(())
                })?;
            }
            Button::Fill => {
                let start = parse(&value(&self.timeline.time, cx))?;
                let gap = parse(&value(&self.timeline.amount, cx))?;
                ensure!(gap >= 100, "Use an interval of at least 0.1 seconds");
                let mut rows = vec![];
                for (i, _) in self
                    .show()
                    .cues
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| !c.disabled)
                {
                    let time = start + rows.len() as u64 * gap;
                    ensure!(
                        time <= sequence::MAX && rows.len() < 10000,
                        "Sequence is too long"
                    );
                    rows.push(sequence::slide(self.show(), i, time));
                }
                self.update_timeline(true, |items| {
                    items.extend(rows);
                    Ok(())
                })?;
            }
            Button::MoveTo(i) | Button::Duplicate(i) | Button::Remove(i) => {
                let time = if matches!(b, Button::Remove(_)) {
                    0
                } else {
                    parse(&value(&self.timeline.time, cx))?
                };
                self.update_timeline(true, |rows| {
                    ensure!(i < rows.len(), "Event unavailable");
                    if matches!(b, Button::Remove(_)) {
                        rows.remove(i);
                    } else {
                        ensure!(rows[i].is_object(), "Invalid event");
                        if matches!(b, Button::Duplicate(_)) {
                            let mut item = rows[i].clone();
                            item["id"] = json!(id());
                            item["time"] = json!(time);
                            rows.push(item);
                        } else {
                            rows[i]["time"] = json!(time);
                        }
                    }
                    Ok(())
                })?;
            }
            _ => {}
        }
        self.sample_keyframes();
        Ok(())
    }
    fn start_timeline_task(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.timeline.task {
            self.timeline.task = true;
            cx.spawn_in(w, async move |this, cx| {
                loop {
                    Timer::after(Duration::from_millis(16)).await;
                    if !this
                        .update_in(cx, |d, w, cx| {
                            if let Err(e) = d.timeline_tick(w, cx) {
                                d.cancel_timeline(cx);
                                d.status = e.to_string();
                                d.sync(cx);
                            }
                            let running = (d.timeline.origin.is_some()
                                && (d.timeline.scope != Scope::Slide
                                    || d.timeline.defaults.speed.0 != 0.))
                                || d.timeline.timecode.receiving();
                            d.timeline.task = running;
                            running
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
    }
    fn timeline_media(&self, pause: bool) -> Result<()> {
        let audio = self.player.0.as_ref();
        let video = self.decoder.as_ref().map(|d| &d.0);
        for (i, player) in [audio, video].into_iter().enumerate() {
            if self.timeline.handles[i]
                && let Some(p) = player
            {
                p.control(MediaControl::Pause(pause))?;
            }
        }
        Ok(())
    }
    fn timeline_tick(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        if self.locked || self.page != "Timeline" {
            self.cancel_timeline(cx);
            return Ok(());
        }
        self.receive_timecode(w, cx)?;
        if self.timeline.origin.is_none() {
            return Ok(());
        }
        let now = self.timeline.elapsed();
        self.timeline.timecode.send(Some(now))?;
        self.timeline.pos = now;
        if self.timeline.recording {
            if now >= sequence::MAX {
                self.timeline.origin = None;
                self.timeline.recording = false;
            }
            cx.notify();
            return Ok(());
        }
        let Some(mut plan) = self.timeline.plan.take() else {
            return Ok(());
        };
        let range = plan.due(now);
        ensure!(range.len() <= 128, "Too many simultaneous timeline events");
        let mut repaint = !range.is_empty() || self.timeline.scope == Scope::Slide;
        for i in range {
            self.fire(&plan.events[i], now, w, cx)?;
        }
        if self.timeline.scope == Scope::Slide {
            self.screen.manual_slide_time(now);
        }
        // Media without an imported duration runs until its native player ends.
        // A clip duration stored by FreeShow is in seconds, rounded to ms at compile time.
        for n in 0..2 {
            if !self.timeline.handles[n] {
                continue;
            }
            let ended = if n == 0 {
                self.player.0.as_ref().is_none_or(|p| p.status().ended)
            } else {
                self.decoder.as_ref().is_none_or(|v| v.0.status().ended)
            };
            if ended
                || self.timeline.media_end[n].is_some_and(|end| now >= end)
                || now == sequence::MAX
            {
                if n == 0 {
                    self.player.0 = None;
                } else {
                    self.stop_motion(cx);
                }
                self.timeline.handles[n] = false;
                repaint = true;
            }
        }
        let reached_end = if self.timeline.scope == Scope::Slide {
            let speed = self.timeline.defaults.speed.0;
            !plan.looping && ((speed > 0. && now >= plan.end) || (speed < 0. && now == 0))
        } else {
            now >= plan.end
        };
        if !self.timeline.timecode.receiving()
            && reached_end
            && !self.timeline.handles.contains(&true)
        {
            if plan.looping {
                self.timeline.origin = Some((Instant::now(), 0));
                self.timeline.pos = 0;
                plan.cursor = 0;
                self.timeline.plan = Some(plan);
            } else {
                self.timeline.timecode.send(None)?;
                self.timeline.origin = None;
                self.timeline.pos = 0;
                self.timeline.set_time(0, w, cx);
            }
        } else {
            self.timeline.plan = Some(plan);
        }
        if repaint {
            self.sync(cx);
        } else {
            cx.notify();
        }
        Ok(())
    }
    fn fire(
        &mut self,
        event: &sequence::Event,
        now: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Operation::*;
        self.timeline.dispatching = true;
        let result = (|| -> Result<()> {
            match &event.op {
                Slide(s, n, line) => {
                    ensure!(
                        self.project()
                            .shows
                            .get(*s)
                            .and_then(|d| d.cues.get(*n))
                            .is_some_and(|c| !c.disabled),
                        "Slide unavailable"
                    );
                    // Reveal a new line on the same live slide without
                    // restarting its transition, media, timers or macros.
                    if self.timeline.origin.is_some()
                        && self.selection.show == *s
                        && self.selection.cue == *n
                        && !self.screen.hide_text
                        && !self.screen.hide_bg
                        && let Some(current) = self.timeline_reveal_step(*n)
                        && *line != current
                    {
                        let target = (*line).min(i32::MAX as usize) as i32;
                        self.screen
                            .step_reveal(target - current.min(i32::MAX as usize) as i32);
                        return Ok(());
                    }
                    self.selection.show = *s;
                    self.take(*n, cx);
                    if *line > 0 {
                        self.screen
                            .step_reveal((*line).min(i32::MAX as usize) as i32);
                    }
                }
                Audio(n) | Video(n) => {
                    let video = matches!(event.op, Video(_));
                    let elapsed = now.saturating_sub(event.time);
                    if event.duration > 0 && elapsed >= event.duration {
                        return Ok(());
                    }
                    let paths = if video {
                        &self.project().media
                    } else {
                        &self.project().audio
                    };
                    ensure!(*n < paths.len(), "Timeline media unavailable");
                    self.execute(
                        if video {
                            Cmd::Motion(Some(*n))
                        } else {
                            Cmd::Audio(*n)
                        },
                        w,
                        cx,
                    )?;
                    self.timeline.handles[video as usize] = true;
                    self.timeline.media_end[video as usize] =
                        (event.duration > 0).then_some(event.time + event.duration);
                    if video {
                        self.execute(Playback(true, MediaControl::Repeat(false)), w, cx)?;
                    }
                    if elapsed > 50 {
                        self.execute(Playback(video, MediaControl::Seek(elapsed)), w, cx)?;
                    }
                }
                Command(name, data) => {
                    let cmd = match name.as_str() {
                        "clear_all" => Clear("All"),
                        "clear_slide" => {
                            self.screen.hide_text = true;
                            return Ok(());
                        }
                        "clear_background" => {
                            self.stop_motion(cx);
                            self.screen.hide_bg = true;
                            return Ok(());
                        }
                        "clear_audio" => Clear("Audio"),
                        "clear_overlays" => Clear("Overlays"),
                        "clear_drawing" => Erase,
                        "next_slide" => Move(1),
                        "previous_slide" => Move(-1),
                        "start_timer" => StartTimer,
                        "index_select_overlay"
                        | "name_select_overlay"
                        | "id_select_overlay"
                        | "clear_overlay" => return self.timeline_overlay(data),
                        _ => {
                            return self.planner.remote(
                                &mut self.screen,
                                name,
                                data["id"]
                                    .as_str()
                                    .or(data["value"].as_str())
                                    .unwrap_or_default(),
                            );
                        }
                    };
                    self.execute(cmd, w, cx)?;
                }
            }
            Ok(())
        })();
        self.timeline.dispatching = false;
        self.screen.advance = None;
        self.advance_on_end = false;
        result
    }
}
