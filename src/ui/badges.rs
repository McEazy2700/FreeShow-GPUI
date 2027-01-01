//! Operator-only layout controls. Bind a click to the rendered immutable
//! show so changing the selection between pointer down/up cannot edit a
//! different occurrence. Neither editing a badge nor reading notes is a take.
use super::*;
use gpui_component::tooltip::Tooltip;
use std::sync::Weak;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flag {
    Notes,
    Disabled,
    Advance,
    End,
    Transition,
    Bindings,
    Background,
    Microphones,
    Audio,
    Effects,
    Overlays,
    Muted,
    Loop,
}

impl Flag {
    fn label(self) -> (&'static str, &'static str) {
        use Flag::*;
        match self {
            Notes => ("notes", "Edit speaker notes"),
            Disabled => ("close", "Enable in layout"),
            Advance => ("clock", "Remove auto advance"),
            End => ("reset", "Remove end marker"),
            Transition => ("layout", "Remove transitions"),
            Bindings => ("functions", "Remove bindings"),
            Background => ("image", "Remove background"),
            Microphones => ("audio", "Remove microphones"),
            Audio => ("music", "Remove audio"),
            Effects => ("paint", "Remove effects"),
            Overlays => ("overlays", "Remove overlays"),
            Muted => ("audio", "Unmute video on next take"),
            Loop => ("refresh", "Disable video looping"),
        }
    }
    fn key(self) -> &'static str {
        use Flag::*;
        match self {
            Disabled => "disabled",
            Advance => "nextTimer",
            End => "end",
            Transition => "transition",
            Bindings => "bindings",
            Background => "background",
            Microphones => "mics",
            Audio => "audio",
            Effects => "effects",
            Overlays => "overlays",
            _ => "",
        }
    }
    fn present(self, cue: &Cue, opts: &V) -> bool {
        use Flag::*;
        let value = &opts[self.key()];
        match self {
            Notes => !cue.notes.is_empty(),
            Disabled | End => value == true,
            Advance => cue.delay > 0,
            Transition => !value.is_null() || !opts["mediaTransition"].is_null(),
            Background => value.as_str().is_some_and(|s| !s.is_empty()),
            Muted | Loop => {
                Background.present(cue, opts)
                    && cue
                        .motion
                        .as_ref()
                        .is_some_and(|m| if self == Muted { m.muted } else { m.repeat })
            }
            _ => value.as_array().is_some_and(|a| !a.is_empty()),
        }
    }
    fn remove(self, project: &Project, show: &Show, n: usize) -> Result<Show> {
        let cue = show
            .cues
            .get(n)
            .ok_or_else(|| anyhow::anyhow!("Missing slide"))?;
        show.ensure_slide_editable(cue)?;
        ensure!(
            self != Self::Notes && self.present(cue, show.options(cue)),
            "Slide setting changed"
        );
        let mut next = show.clone();
        match self {
            Self::Muted | Self::Loop => bindings::assign(
                &mut next,
                cue,
                project,
                if self == Self::Muted {
                    bindings::Binding::Muted
                } else {
                    bindings::Binding::Loop
                },
            )?,
            _ => {
                let node = &mut next.order()[cue.index];
                let opts = if cue.child {
                    &mut node["children"][&cue.id]
                } else {
                    node
                };
                let opts = opts
                    .as_object_mut()
                    .ok_or_else(|| anyhow::anyhow!("Invalid slide settings"))?;
                opts.remove(self.key());
                if self == Self::Transition {
                    opts.remove("mediaTransition");
                }
            }
        }
        next.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
        next.compile()?;
        Ok(next)
    }
}

fn time(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    } else {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            (seconds / 60) % 60,
            seconds % 60
        )
    }
}
impl Desk {
    fn badge_click(
        &mut self,
        owner: &Weak<Show>,
        n: usize,
        flag: Flag,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.page == "Show"
                && !self.welcome.active()
                && !self.marks.active()
                && !self.focus_active()
                && std::ptr::eq(owner.as_ptr(), self.show())
                && n < self.show().cues.len(),
            "Slide changed"
        );
        if flag == Flag::Notes {
            self.selection.cue = n;
            self.execute(Cmd::Page("Edit"), w, cx)?;
            self.editor.notes.update(cx, |f, cx| f.focus(w, cx));
        } else {
            ensure!(!self.locked, "Unlock output first");
            let next = flag.remove(self.project(), self.show(), n)?;
            self.checkpoint();
            self.selection.project.shows[self.selection.show] = Arc::new(next);
            self.changed(w, cx);
        }
        Ok(())
    }
    fn badge(&self, flag: Flag, n: usize, cx: &Context<Self>) -> Stateful<Div> {
        let owner = Arc::downgrade(&self.project().shows[self.selection.show]);
        let (name, hint) = flag.label();
        row()
            .id(SharedString::from(format!("flag-{n}-{flag:?}")))
            .h(px(19.))
            .px(px(3.))
            .gap(px(2.))
            .flex_none()
            .rounded_sm()
            .bg(rgba(0x101018db))
            .text_color(rgb(0xffffff))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(if flag == Flag::Notes { 0x484967 } else { RED })))
            .child(icon(name, 13., TEXT))
            .tooltip(move |w, cx| Tooltip::new(tr(hint)).build(w, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |d, _, w, cx| {
                cx.stop_propagation();
                w.focus(&d.focus);
                d.status.clear();
                if let Err(e) = d.badge_click(&owner, n, flag, w, cx) {
                    d.status = e.to_string();
                }
                d.sync(cx);
            }))
    }
    pub(super) fn slide_flags(&self, n: usize, width: f32, cx: &Context<Self>) -> Option<Div> {
        use Flag::*;
        if width < 54. || self.marks.active() || self.welcome.active() {
            return None;
        }
        let cue = &self.show().cues[n];
        let opts = self.show().options(cue);
        let mut row = row()
            .absolute()
            .left(px(9.))
            .top(px(9.))
            .gap(px(2.))
            .text_size(px(12.));
        let mut available = width - 9.;
        let mut any = false;
        for flag in [
            Disabled,
            Advance,
            End,
            Transition,
            Bindings,
            Background,
            Audio,
            Overlays,
            Microphones,
            Effects,
            Muted,
            Loop,
        ] {
            if !flag.present(cue, opts) {
                continue;
            }
            if available < 21. {
                break;
            }
            let mut badge = self.badge(flag, n, cx);
            available -= 21.;
            if flag == Advance {
                let label = time(cue.delay);
                let needed = label.len() as f32 * 8. + 3.;
                if needed <= available {
                    badge = badge.child(label);
                    available -= needed;
                }
            }
            row = row.child(badge);
            any = true;
        }
        any.then_some(row)
    }
    pub(super) fn caption_flags(
        &self,
        mut line: Div,
        n: usize,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let cue = &self.show().cues[n];
        if width > 85. && !self.marks.active() && !self.welcome.active() && !cue.notes.is_empty() {
            line = line.child(self.badge(Flag::Notes, n, cx));
        }
        if width > 105. && self.show().ensure_slide_editable(cue).is_err() {
            line = line.child(icon("locked", 12., MUTED));
        }
        line
    }
}

pub(super) fn contrast(c: u32) -> u32 {
    // WCAG relative luminance. Pick the more legible of white and black.
    fn linear(channel: u32) -> f32 {
        let value = (channel & 255) as f32 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    let y = 0.2126 * linear(c >> 16) + 0.7152 * linear(c >> 8) + 0.0722 * linear(c);
    if y > 0.17912878 { 0 } else { 0xffffff }
}

#[cfg(test)]
mod tests {
    use super::{Flag, contrast, time};
    use crate::{Project, Show, json};
    #[test]
    fn removal_only_changes_the_target_occurrence() {
        let p = Project::empty();
        let mut s = Show::new("Service", &[("A", "First"), ("B", "Next")]);
        let parent = s.cues[0].id.clone();
        let child = s.cues[1].id.clone();
        s.data["slides"][&parent]["children"] = json!([child]);
        let entry = json!({"id":parent,"nextTimer":5,"children":{(child.clone()):{
            "transition":{"type":"fade"},"mediaTransition":{},"nextTimer":42,"other":true
        }}});
        *s.order() = vec![entry.clone(), entry.clone()];
        s.compile().unwrap();
        let edited = Flag::Transition.remove(&p, &s, 3).unwrap();
        let opts = edited.options(&edited.cues[3]);
        assert_eq!(opts, &json!({"nextTimer":42,"other":true}));
        assert_eq!(edited.options(&edited.cues[0]), &entry);
        let edited = Flag::Advance.remove(&p, &edited, 3).unwrap();
        assert_eq!(
            edited.cues.iter().map(|c| c.delay).collect::<Vec<_>>(),
            [5, 42, 5, 0]
        );
        assert!(Flag::Advance.remove(&p, &edited, 3).is_err());
        assert_eq!(s.cues[3].delay, 42);
        s.order()[1]["locked"] = json!(true);
        assert!(Flag::Advance.remove(&p, &s, 3).is_err());
    }
    #[test]
    fn inherited_background_is_never_an_editable_marker() {
        let mut s = Show::new("Test", &[("A", "First"), ("B", "Second")]);
        s.data["media"] = json!({"m":{"path":"local.mp4"}});
        s.order()[0]["background"] = json!("m");
        s.compile().unwrap();
        assert!(s.cues[1].motion.is_some());
        for flag in [Flag::Muted, Flag::Background, Flag::Loop] {
            assert!(flag.present(&s.cues[0], s.options(&s.cues[0])));
            assert!(!flag.present(&s.cues[1], s.options(&s.cues[1])));
        }
    }
    #[test]
    fn readable_captions_and_timer_units() {
        assert_eq!(contrast(0xffee00), 0);
        assert_eq!(contrast(0x010080), 0xffffff);
        assert_eq!(time(59), "59s");
        assert_eq!(time(60), "1:00");
        assert_eq!(time(3663), "1:01:03");
        let prefs: crate::views::Preferences = serde_json::from_str("{}").unwrap();
        assert!(!prefs.full_colors);
    }
}
