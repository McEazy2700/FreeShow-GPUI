//! Session-only acknowledgements of action dispatch. A label can only be a
//! compiled string literal. Neither a user-supplied action name nor its
//! arguments (including clipboard data and endpoints) belong in this log.
#[cfg(test)]
mod tests;
mod view;
mod wire;

use crate::{actions::Actions, remote};
use freeshow_controls::{Action, Source as Input};
use std::{collections::VecDeque, time::SystemTime};

const MAX: usize = 200;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Midi,
    Osc,
    Api,
    Remote,
    Slide,
    Sequence,
    Functions,
    Output,
    ApiSequence,
    SlideSequence,
    Automatic,
}
impl Source {
    fn label(self) -> &'static str {
        match self {
            Self::Midi => "MIDI",
            Self::Osc => "OSC",
            Self::Api => "API",
            Self::Remote => "LAN remote",
            Self::Slide => "Slide",
            Self::Sequence => "Actions",
            Self::Functions => "Functions",
            Self::Output => "Output button",
            Self::ApiSequence => "API sequence",
            Self::SlideSequence => "Slide sequence",
            Self::Automatic => "Automatic",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Event {
    source: Source,
    name: &'static str,
}
impl Event {
    fn new(source: Source, name: &'static str) -> Self {
        Self { source, name }
    }
    pub(crate) fn signal(input: &Input, action: &Action) -> Self {
        use Action::*;
        let source = match input {
            Input::Midi { .. } => Source::Midi,
            Input::Osc(_) => Source::Osc,
        };
        let name = match action {
            Next => "next_slide",
            Previous => "previous_slide",
            NextShow => "next_project_item",
            PreviousShow => "previous_project_item",
            NextGroup => "next_group",
            GoTo(_) | Cue { .. } => "index_select_slide",
            ProjectItem(_) => "index_select_project_item",
            Show { start: true, .. } => "start_show",
            Show { start: false, .. } => "id_select_show",
            NamedShow(_) => "name_select_show",
            Group(_) => "id_select_group",
            NamedSlide(_) => "name_select_slide",
            ClearAll => "clear_all",
            ClearSlide => "clear_slide",
            ClearOverlays => "clear_overlays",
            ClearBackground => "clear_background",
            ClearAudio => "clear_audio",
            ClearNextTimer => "clear_next_timer",
            ClearDrawing => "clear_drawing",
            StopTimers => "stop_timers",
            StartTimer => "start_timer",
            Timer { action, .. } => match action.as_str() {
                "id_pause_timer" | "name_pause_timer" => "pause_timer",
                "id_start_timer" | "name_start_timer" | "start_timer" => "start_timer",
                "id_stop_timer" | "name_stop_timer" => "stop_timer",
                "pause_timers" => "pause_timers",
                _ => "timer_control",
            },
            Overlay(_) => "index_select_overlay",
            VideoToggle => "toggle_playing_media",
            VideoLoop => "toggle_media_loop",
            VideoMute => "toggle_media_mute",
            VideoSeek(_) => "video_seekto",
            AudioPause => "pause_audio",
            AudioResume => "resume_audio",
            AudioSeek(_) => "audio_seekto",
            AudioVolume(_) => "change_volume",
            AudioMute => "mute_audio",
            Countdown(_) => "set_next_slide_timer",
        };
        Self::new(source, name)
    }
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    event: Event,
    count: u64,
    time: SystemTime,
}
#[derive(Default)]
pub(crate) struct History(VecDeque<Entry>);
impl History {
    fn record_at(&mut self, event: Event, time: SystemTime) {
        if let Some(last) = self.0.front_mut()
            && last.event == event
        {
            last.count = last.count.saturating_add(1);
            last.time = time;
            return;
        }
        if self.0.len() == MAX {
            self.0.pop_back();
        }
        self.0.push_front(Entry {
            event,
            count: 1,
            time,
        });
    }
    pub(crate) fn record(&mut self, event: Event) {
        self.record_at(event, SystemTime::now());
    }
    fn clear(&mut self) {
        self.0.clear();
    }
    pub(crate) fn api(&mut self, action: &str) {
        if let Some(name) = wire::key(action) {
            self.record(Event::new(Source::Api, name));
        }
    }
    pub(crate) fn step(&mut self, source: Source, action: &'static str) {
        self.record(Event::new(source, action));
    }
    pub(crate) fn remote(&mut self, action: remote::Action) {
        use remote::Action::*;
        self.step(
            Source::Remote,
            match action {
                Take(..) => "index_select_slide",
                First => "first_slide",
                Last => "last_slide",
                Text => "toggle_text",
                Next => "next_slide",
                Previous => "previous_slide",
                PreviousGroup => "previous_group",
                NextGroup => "next_group",
                Background => "toggle_background",
                Clear => "clear_all",
            },
        );
    }
    pub(crate) fn automatic(&mut self) {
        self.step(Source::Automatic, "next_slide");
    }
    pub(crate) fn attached(&mut self, actions: &Actions) {
        for (enabled, name) in [
            (actions.clear_audio, "clear_audio"),
            (actions.clear_overlays, "clear_overlays"),
            (actions.stop_timers, "stop_timers"),
            (actions.clear_background, "clear_background"),
        ] {
            if enabled {
                self.step(Source::Slide, name);
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn last(&self) -> Option<(Source, &'static str, u64)> {
        self.0
            .front()
            .map(|e| (e.event.source, e.event.name, e.count))
    }
}
