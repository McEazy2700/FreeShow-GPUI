//! Explicit local configuration. The only bytes sent are the ones in the
//! snapshot that the operator inspected, never data taken from the wire.
use super::*;
pub(super) use request::Request;
use request::{Grant, Signal};
mod client;
mod request;
#[cfg(test)]
mod tests;
mod view;

pub(super) struct Editor {
    name: Field,
    url: Field,
    body: Field,
    method: &'static str,
    mime: &'static str,
    review: Option<Signal>,
    grant: Option<Grant>,
    busy: bool,
    notice: String,
}
impl Editor {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            name: field("cue", "Emitter ID", 1, w, cx),
            url: field("", "https://…", 1, w, cx),
            body: field("", "Optional request body", 2, w, cx),
            method: "POST",
            mime: "application/json",
            review: None,
            grant: None,
            busy: false,
            notice: String::new(),
        }
    }
    fn snapshot(&self, cx: &App) -> Result<Signal> {
        let s = Signal::new(
            &value(&self.name, cx),
            &value(&self.url, cx),
            self.method,
            self.mime,
            &value(&self.body, cx),
        )?;
        ensure!(s.url.len() <= 512, "Address too long");
        Ok(s)
    }
    fn cancel(&mut self) {
        self.grant = None;
        self.review = None;
    }
    fn take(&mut self, req: &Request, arrival: Instant) -> Result<Signal> {
        ensure!(!self.busy, "Request in progress");
        let now = Instant::now();
        ensure!(
            self.grant
                .as_ref()
                .is_some_and(|g| g.eligible(req, arrival, now)),
            "Review HTTP request locally"
        );
        Ok(self.grant.take().unwrap().signal)
    }
}
impl Desk {
    pub(super) fn emit_reviewed(
        &mut self,
        req: Request,
        queued: Option<Instant>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.api_running() && !self.locked && self.page != "Edit",
            "Unavailable"
        );
        let signal = self.api.emitter.take(
            &req,
            queued.ok_or_else(|| anyhow::anyhow!("Live request required"))?,
        )?;
        self.send_signal(signal, cx);
        Ok(())
    }
    fn send_signal(&mut self, signal: Signal, cx: &mut Context<Self>) {
        let generation = self.api_generation();
        let editor = &mut self.api.emitter;
        editor.cancel();
        editor.busy = true;
        editor.notice = "Sending reviewed HTTP request…".into();
        let worker = cx
            .background_executor()
            .spawn(async move { client::send(signal) });
        cx.spawn(async move |desk, cx| {
            let result = worker.await;
            let _ = desk.update(cx, |d, cx| {
                if d.api_generation() != generation {
                    return;
                }
                let e = &mut d.api.emitter;
                e.busy = false;
                e.notice = match result {
                    Ok(code) => format!("HTTP request accepted ({code})"),
                    Err(_) => {
                        "No success response. Check the receiver before sending again.".into()
                    }
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn guard_emitter(&mut self) -> bool {
        let cancel = self.locked || self.page == "Edit";
        let e = &mut self.api.emitter;
        if e.grant
            .as_ref()
            .is_some_and(|g| cancel || g.at.elapsed() >= Duration::from_secs(30))
        {
            e.cancel();
            e.notice = "HTTP approval ended".into();
            return true;
        }
        false
    }
}
