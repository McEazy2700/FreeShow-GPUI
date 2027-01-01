//! Operator-reviewed live microphone output. A streaming worker owns one
//! connection only, with no retries, automatic device changes or saved secrets.
use super::*;
use crate::{microphone::mp4::Permission, recording::Grant};
use anyhow::Context as _;
use client::Target;
use std::sync::atomic::{
    AtomicBool,
    Ordering::{Acquire, Release},
};
use zeroize::Zeroizing;
mod client;
mod encode;
#[cfg(test)]
mod tests;

struct Review {
    target: Target,
    input: Permission,
}
#[derive(Default)]
struct State {
    stop: AtomicBool,
    on_air: AtomicBool,
}
struct Job {
    state: Arc<State>,
    handle: std::thread::JoinHandle<Result<()>>,
    address: String,
}
fn transmit(review: Review, state: &State) -> Result<()> {
    let mut io = review.target.connect(&state.stop)?;
    if state.stop.load(Acquire) {
        return Ok(());
    }
    let mut audio = review.input.attach_stream()?;
    stream(&mut io, &mut audio, state, Instant::now, || {
        review.input.active()
    })
}
fn stream(
    io: &mut impl std::io::Write,
    audio: &mut freeshow_media::broadcast::record::audio::Audio,
    state: &State,
    capture_start: impl FnOnce() -> Instant,
    active: impl Fn() -> bool,
) -> Result<()> {
    let mut stream = encode::Stream::start(io)?;
    let origin = capture_start();
    let mut end = 0;
    state.on_air.store(true, Release);
    while !state.stop.load(Acquire) && active() {
        end += 200_000;
        let due = origin + Duration::from_millis(100) + Duration::from_nanos(end as u64 * 100);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        if state.stop.load(Acquire) || !active() {
            break;
        }
        ensure!(
            due.elapsed() < Duration::from_secs(1),
            "Icecast connection stalled"
        );
        audio.write_until(origin, end, |pcm, _, _| {
            if state.stop.load(Acquire) || !active() {
                return Ok(());
            }
            stream.audio(io, pcm, false)
        })?;
    }
    state.on_air.store(false, Release);
    stream.audio(io, &[0; 1920], true)?;
    ensure!(
        state.stop.load(Acquire),
        "Icecast stopped because the microphone closed"
    );
    Ok(())
}
pub(super) struct Panel {
    address: Field,
    password: Field,
    review: Option<Review>,
    grant: Option<Grant<bool>>,
    job: Option<Job>,
    message: String,
    live: bool,
}
fn password(w: &mut Window, cx: &mut Context<Desk>) -> Field {
    cx.new(|cx| {
        InputState::new(w, cx)
            .masked(true)
            .placeholder("Source password")
    })
}
impl Panel {
    pub fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            address: field(
                "http://127.0.0.1:8000/stream.opus",
                "Icecast mount URL",
                1,
                w,
                cx,
            ),
            password: password(w, cx),
            review: None,
            grant: None,
            job: None,
            message: String::new(),
            live: false,
        }
    }
    pub fn stop(&mut self) {
        self.grant = None;
        self.review = None;
        if let Some(job) = &self.job {
            job.state.stop.store(true, Release);
            self.message = "Disconnecting…".into();
        }
    }
    fn start(&mut self) -> Result<()> {
        self.grant = None;
        ensure!(self.job.is_none(), "Stop the existing stream first");
        let review = self.review.take().context("Review this stream first")?;
        ensure!(review.input.active(), "Microphone closed. Review again.");
        let state = Arc::new(State::default());
        let signal = state.clone();
        let address = review.target.url.to_string();
        let handle = std::thread::Builder::new()
            .name("icecast".into())
            .spawn(move || transmit(review, &signal))?;
        self.job = Some(Job {
            state,
            handle,
            address,
        });
        self.message = "Connecting…".into();
        Ok(())
    }
}
#[derive(Clone, Copy, Debug)]
enum Action {
    Review,
    Cancel,
    Start,
    Stop,
    Allow,
    Revoke,
}
fn key(cx: &Context<Desk>, label: &'static str, action: Action) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("icecast-{action:?}-{label}")))
        .flex_none()
        .px_2()
        .h(px(30.))
        .rounded_sm()
        .bg(theme::chrome(0x424957))
        .cursor_pointer()
        .hover(|s| s.bg(theme::chrome(0x626779)))
        .child(label)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.icecast_action(action, w, cx) {
                d.icecast.message = e.to_string()
            }
            cx.notify();
        }))
}
impl Desk {
    fn icecast_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.icecast.grant = None;
        if matches!(action, Action::Stop) {
            self.icecast.stop();
            return Ok(());
        }
        ensure!(
            self.page == "Icecast" && !self.locked,
            "Unlock and open Icecast"
        );
        let gen_id = self.recording_generation();
        let input = self.microphone.mp4_input();
        let p = &mut self.icecast;
        match action {
            Action::Review => {
                ensure!(p.job.is_none(), "Stop the current stream");
                let input = input.context("Start and unmute a 44.1 or 48 kHz microphone first")?;
                let pass = Zeroizing::new(value(&p.password, cx));
                let target = Target::parse(&value(&p.address, cx), &pass)?;
                p.password = password(w, cx);
                p.review = Some(Review { target, input });
                p.message.clear();
            }
            Action::Cancel => {
                p.review = None;
                p.password = password(w, cx);
                p.message.clear();
            }
            Action::Start => {
                ensure!(
                    p.review
                        .as_ref()
                        .is_some_and(|r| Some(&r.input) == input.as_ref()),
                    "Review the current microphone again"
                );
                p.start()?;
            }
            Action::Allow => {
                ensure!(
                    p.review.is_some() || p.job.is_some(),
                    "Review the stream first"
                );
                p.grant = Some(Grant::new(
                    gen_id.context("Enable the local API first")?,
                    p.job.is_none(),
                ));
            }
            Action::Revoke | Action::Stop => {}
        }
        Ok(())
    }
    pub(crate) fn api_icecast(&mut self, requested: Option<bool>, queued: Instant) -> Result<()> {
        let grant = self
            .icecast
            .grant
            .take()
            .context("Approve Icecast locally first")?;
        ensure!(self.page == "Icecast", "Open Icecast");
        let start = grant.redeem(
            self.recording_generation()
                .context("Unlock the desk and enable the API")?,
            queued,
            Instant::now(),
        )?;
        ensure!(
            requested.is_none_or(|v| v == start),
            "Review the correct Icecast operation"
        );
        if start {
            ensure!(
                self.icecast
                    .review
                    .as_ref()
                    .is_some_and(|r| Some(r.input.clone()) == self.microphone.mp4_input()),
                "Review the microphone first"
            );
            self.icecast.start()
        } else {
            ensure!(self.icecast.job.is_some(), "Icecast is offline");
            self.icecast.stop();
            Ok(())
        }
    }
    pub(crate) fn tick_icecast(&mut self) -> bool {
        let gen_id = self.recording_generation();
        let p = &mut self.icecast;
        let mut refresh = false;
        let cancel = self.page != "Icecast" || self.locked;
        if p.review
            .as_ref()
            .is_some_and(|r| cancel || Some(r.input.clone()) != self.microphone.mp4_input())
        {
            p.review = None;
            p.grant = None;
            p.message = "Review cancelled".into();
            refresh = true;
        }
        if p.grant
            .as_ref()
            .is_some_and(|g| cancel || !g.current(gen_id, Instant::now()))
        {
            p.grant = None;
            refresh = true;
        }
        if let Some(job) = &p.job {
            if job.handle.is_finished() {
                let job = p.job.take().unwrap();
                p.message = match job
                    .handle
                    .join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("Icecast worker stopped")))
                {
                    Ok(()) => "Disconnected".into(),
                    Err(e) => e.to_string(),
                };
                p.grant = None;
                p.live = false;
                return true;
            }
            if !p.live && job.state.on_air.load(Acquire) && !job.state.stop.load(Acquire) {
                p.live = true;
                p.message = "Live • Opus stereo • 96 kb/s".into();
                refresh = true;
            }
        }
        refresh
    }
    pub(crate) fn icecast_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        if self.icecast.job.is_none() {
            return head;
        }
        head.child(
            key(
                cx,
                if self.icecast.live {
                    "Icecast LIVE • Stop"
                } else {
                    "Icecast • Stop"
                },
                Action::Stop,
            )
            .bg(theme::chrome(0xa02a4b)),
        )
    }
    pub(crate) fn icecast_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let p = &self.icecast;
        let mut body=col().id("icecast-source").size_full().overflow_y_scroll().p_4().gap_3().text_sm()
            .child(row().gap_2().child(div().font_weight(FontWeight::BOLD).child("Icecast")).child(crate::ui::button(cx,"","Microphone",Page("Microphone"))))
            .child("Only the active microphone is sent. Muting or pausing sends silence. Closing the input ends the stream.")
            .child(div().text_color(rgb(0xffdd88)).child(p.message.clone()));
        if let Some(job) = &p.job {
            body = body.child(job.address.clone()).child(row().child(key(
                cx,
                "Stop stream",
                Action::Stop,
            )));
        } else if let Some(r) = &p.review {
            body=body.child("Start sending the live microphone to this mount?").child(r.target.url.to_string())
                .when(r.target.url.scheme()=="http",|b|b.child(div().text_color(rgb(0xffbb70)).child("Unencrypted connection. Anyone monitoring the network can read the password and audio.")))
                .child(row().gap_2().child(key(cx,"Start stream",Action::Start)).child(key(cx,"Cancel",Action::Cancel)));
        } else {
            return main.child(body.child("Use HTTPS or the IP address of a trusted local server. Include the mount path.")
                .child(Input::new(&p.address)).child("Source password • kept in memory only").child(Input::new(&p.password))
                .child(row().gap_2().child(key(cx,"Review stream",Action::Review)).child(key(cx,"Clear password",Action::Cancel))));
        }
        main.child(body.when(self.api_running(), |b| {
            b.child(row().child(if p.grant.is_some() {
                key(cx, "Revoke API permission", Action::Revoke)
            } else {
                key(
                    cx,
                    if p.job.is_none() {
                        "Allow API start once • 30s"
                    } else {
                        "Allow API stop once • 30s"
                    },
                    Action::Allow,
                )
            }))
        }))
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.stop();
    }
}
