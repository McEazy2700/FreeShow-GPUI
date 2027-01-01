//! A controller can request shutdown. Only the operator can confirm it.
use super::*;
#[derive(Default)]
pub(super) struct Request {
    pending: Option<Instant>,
    next: Option<Instant>,
}
impl Request {
    pub(super) fn ask(&mut self, now: Instant) -> Result<()> {
        ensure!(
            self.next.is_none_or(|next| now >= next),
            "Already requested"
        );
        self.pending = Some(now + Duration::from_secs(30));
        self.next = Some(now + Duration::from_secs(60));
        Ok(())
    }
    pub(super) fn expire(&mut self, now: Instant, cancel: bool) -> bool {
        if self
            .pending
            .is_some_and(|deadline| cancel || now >= deadline)
        {
            self.pending = None;
            return true;
        }
        false
    }
    pub(super) fn visible(&self, now: Instant) -> bool {
        self.pending.is_some_and(|deadline| now < deadline)
    }
    fn take(&mut self, now: Instant) -> bool {
        self.pending.take().is_some_and(|deadline| now < deadline)
    }
}
impl Desk {
    pub(in crate::api) fn close_request(&self, cx: &Context<Self>) -> Div {
        let button = |label: &'static str, accept: bool| {
            row()
                .id(label)
                .h(px(30.))
                .px_2()
                .cursor_pointer()
                .rounded_sm()
                .bg(rgb(if accept { 0x842440 } else { 0x364361 }))
                .hover(|s| s.bg(rgb(0x566684)))
                .child(label)
                .on_click(cx.listener(move |d, _, w, cx| {
                    if d.api.close.take(Instant::now())
                        && accept
                        && !d.locked
                        && d.page == "API"
                        && d.api_running()
                    {
                        if let Err(e) = d.execute(Quit, w, cx) {
                            d.api.notice = format!("Could not close • {e}");
                            cx.notify();
                        }
                    } else {
                        cx.notify();
                    }
                }))
        };
        col()
            .gap_2()
            .flex_none()
            .child("A controller requested shutdown. Closing stops outputs, sharing and recording.")
            .child(
                row()
                    .gap_2()
                    .child(button("Keep open", false))
                    .child(button("Save and quit", true)),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::{Duration, Instant, Request};
    #[test]
    fn single_local_decision_expiry_lock_and_cooldown() {
        let mut s = Request::default();
        let t = Instant::now();
        assert!(!s.take(t));
        s.ask(t).unwrap();
        assert!(s.visible(t));
        assert!(s.take(t));
        assert!(!s.take(t));
        assert!(s.ask(t).is_err());
        let later = t + Duration::from_secs(60);
        s.ask(later).unwrap();
        assert!(!s.take(later + Duration::from_secs(30)));
        let end = later + Duration::from_secs(61);
        s.ask(end).unwrap();
        assert!(s.expire(end, true));
        assert!(!s.take(end));
    }
}
