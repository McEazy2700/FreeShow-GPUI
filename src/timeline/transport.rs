//! Transport for the currently selected show's arrangement. Only the local
//! desk can record or take control of the project clock.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Transport {
    Play,
    Pause,
    Stop,
    Seek(u64),
}

impl Desk {
    pub(crate) fn api_timeline(
        &mut self,
        request: Transport,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Transport::*;
        let t = &self.timeline;
        ensure!(
            !t.recording && !t.timecode.armed(),
            "Timeline is under local control"
        );
        ensure!(t.scope == Scope::Show, "Choose the show timeline");
        let playing = t.origin.is_some();
        if self.page != "Timeline" {
            ensure!(
                self.page == "Show" && request == Play,
                "Open the show timeline first"
            );
            // Check before switching views or disarming any local actions.
            ensure!(!actions(self.track()).is_empty(), "No show timeline");
            self.execute(Cmd::Page("Timeline"), w, cx)?;
        }
        let button = match request {
            Play if playing => return Ok(()),
            Pause if !playing => return Ok(()),
            Play | Pause => Button::Play,
            Stop => Button::Stop,
            Seek(pos) => {
                ensure!(pos <= sequence::MAX, "Time exceeds one day");
                let end = match &self.timeline.plan {
                    Some(plan) => plan.end,
                    None => {
                        Plan::build(
                            self.project(),
                            self.selection.show,
                            self.selection.cue,
                            Scope::Show,
                        )?
                        .end
                    }
                };
                ensure!(pos <= end, "Time past the end of this arrangement");
                if playing {
                    self.timeline_button(Button::Play, w, cx)?;
                }
                self.timeline_button(Button::Jump(pos), w, cx)?;
                if !playing {
                    return Ok(());
                }
                Button::Play
            }
        };
        if let Err(err) = self.timeline_button(button, w, cx) {
            self.cancel_timeline(cx);
            self.sync(cx);
            return Err(err);
        }
        Ok(())
    }
}
