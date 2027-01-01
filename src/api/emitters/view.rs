use super::*;
#[derive(Clone, Copy, Debug)]
enum Choice {
    Open,
    Method(&'static str),
    Mime(&'static str),
    Review,
    Allow,
    Send,
    Back,
    Close,
}
fn button(cx: &Context<Desk>, label: &'static str, choice: Choice, active: bool) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("http-{choice:?}")))
        .h(px(30.))
        .px_2()
        .flex_none()
        .rounded_sm()
        .cursor_pointer()
        .bg(rgb(if active { 0x9c275b } else { 0x343c4e }))
        .hover(|s| s.bg(rgb(0x575e73)))
        .child(label)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.edit_signal(choice, w, cx) {
                d.api.emitter.notice = e.to_string();
            }
            cx.notify();
        }))
}
impl Desk {
    fn edit_signal(&mut self, op: Choice, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let enabled = self.api_running() && !self.locked && self.page == "API";
        let e = &mut self.api.emitter;
        e.notice.clear();
        match op {
            Choice::Close => {
                ensure!(!e.busy, "Request in progress");
                self.api.emitter = Editor::new(w, cx);
                self.api.http_open = false;
            }
            Choice::Back => {
                e.cancel();
            }
            _ => {
                ensure!(enabled && !e.busy && e.grant.is_none(), "Unavailable");
                match op {
                    Choice::Open => self.api.http_open = true,
                    Choice::Method(m) => e.method = m,
                    Choice::Mime(m) => e.mime = m,
                    Choice::Review => e.review = Some(e.snapshot(cx)?),
                    Choice::Send | Choice::Allow => {
                        let snapshot = e.snapshot(cx)?;
                        ensure!(
                            e.review.as_ref() == Some(&snapshot),
                            "Check the updated fields"
                        );
                        e.cancel();
                        if matches!(op, Choice::Send) {
                            self.send_signal(snapshot, cx);
                        } else {
                            e.grant = Some(Grant {
                                signal: snapshot,
                                at: Instant::now(),
                            });
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }
        Ok(())
    }
    pub(in crate::api) fn emitter_view(&self, cx: &Context<Self>) -> Div {
        let e = &self.api.emitter;
        let wrap = || row().gap_2().flex_wrap().flex_none();
        let mut panel = col().gap_2().flex_none();
        if !self.api.http_open {
            return panel.child(wrap().child(button(cx, "HTTP emitter", Choice::Open, false)));
        }
        panel = panel
            .child("HTTP emitter • session only")
            .child("Use a trusted receiver. Keep passwords and access tokens out of these fields.");
        if let Some(signal) = e
            .review
            .as_ref()
            .or_else(|| e.grant.as_ref().map(|g| &g.signal))
        {
            // Split even long unbroken URLs into visible lines.
            let text = format!(
                "{}   {}   {}\n{}\n{}",
                signal.id, signal.method, signal.mime, signal.url, signal.body
            );
            for line in text.lines() {
                let chars: Vec<_> = line.chars().collect();
                for part in chars.chunks(30) {
                    panel = panel.child(div().child(part.iter().collect::<String>()));
                }
            }
            if signal.url.starts_with("http:") {
                panel = panel.child("Plain HTTP • unencrypted");
            }
            if e.grant.is_some() {
                panel = panel
                    .child("Any local API client can trigger this request once within 30 seconds.")
                    .child(wrap().child(button(cx, "Revoke", Choice::Back, true)));
            } else {
                panel=panel.child("Send now, or allow one authenticated client to send this exact request in the next 30 seconds.").child(wrap()
                    .child(button(cx,"Edit",Choice::Back,false))
                    .child(button(cx,"Send now",Choice::Send,false))
                    .child(button(cx,"Allow once",Choice::Allow,true)));
            }
        } else if !e.busy {
            let mut method = wrap();
            for m in ["GET", "POST", "PUT"] {
                method = method.child(button(cx, m, Choice::Method(m), e.method == m));
            }
            let mut mime = wrap();
            for (label, m) in [
                ("None", ""),
                ("JSON", "application/json"),
                ("Text", "text/plain"),
                ("Form", "application/x-www-form-urlencoded"),
            ] {
                mime = mime.child(button(cx, label, Choice::Mime(m), e.mime == m));
            }
            panel = panel
                .child("Emitter ID")
                .child(Input::new(&e.name))
                .child("Address")
                .child(Input::new(&e.url))
                .child(method)
                .child("Content type")
                .child(mime)
                .child("Body • leave empty for GET")
                .child(Input::new(&e.body))
                .child(
                    wrap()
                        .child(button(cx, "Review HTTP request", Choice::Review, false))
                        .child(button(cx, "Clear and close", Choice::Close, false)),
                );
        }
        panel.child(e.notice.clone())
    }
}
