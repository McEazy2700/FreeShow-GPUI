//! Optional, session-scoped FreeShow API. Only the local operator can enable
//! the listener. A request comes from one live connection, never a document.
use super::*;
use anyhow::Context as _;
pub(crate) mod archive;
mod arrangement;
mod change_variable;
mod chat;
mod close;
mod command;
mod content;
mod emitters;
mod live;
#[cfg(test)]
mod macro_checks;
mod panel;
mod projects;
mod snapshot;
#[cfg(test)]
mod tests;
mod thumbnails;
mod wire;
pub(crate) use command::Track;
use wire::Server;
use zeroize::Zeroizing;

pub(super) struct Panel {
    chat: chat::Chat,
    emitter: emitters::Editor,
    close: close::Request,
    http_open: bool,
    pub(crate) obs_session: std::sync::Arc<()>,
    pub(crate) playback: crate::audio::PlaybackAccess,
    thumbnails: thumbnails::State,
    pub(crate) still: Option<crate::slide_image::Grant>,
    archive: archive::State,
    projects: projects::Queue,
    port: Field,
    password: Field,
    server: Option<Server>,
    generation: u64,
    clients: usize,
    notice: String,
    pub(super) owns_lock: bool,
    restore: Option<freeshow_controls::Action>,
}
impl Panel {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            chat: chat::Chat::new(w, cx),
            emitter: emitters::Editor::new(w, cx),
            close: Default::default(),
            http_open: false,
            obs_session: Default::default(),
            playback: Default::default(),
            thumbnails: thumbnails::State::default(),
            still: None,
            archive: archive::State::default(),
            projects: projects::Queue::default(),
            port: field("5505", "WebSocket port", 1, w, cx),
            password: cx.new(|cx| InputState::new(w, cx).masked(true).default_value(id())),
            server: None,
            generation: 0,
            clients: 0,
            notice: String::new(),
            owns_lock: false,
            restore: None,
        }
    }
    fn stop(&mut self, w: &mut Window, cx: &mut Context<Desk>) {
        self.chat = chat::Chat::new(w, cx);
        self.emitter = emitters::Editor::new(w, cx);
        self.http_open = false;
        self.close = Default::default();
        self.obs_session = Default::default();
        self.playback = Default::default();
        self.thumbnails.stop(w);
        self.still = None;
        self.archive = archive::State::default();
        self.server = None;
        self.generation = self.generation.wrapping_add(1);
        self.clients = 0;
        self.owns_lock = false;
        self.restore = None;
        self.notice = "API stopped".into();
    }
}
impl Desk {
    pub(crate) fn api_running(&self) -> bool {
        self.api
            .server
            .as_ref()
            .is_some_and(|server| server.listening())
    }

    pub(crate) fn api_generation(&self) -> u64 {
        self.api.generation
    }

    fn start_api(&mut self, rest: bool, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        ensure!(self.api.server.is_none(), "API already running");
        let port = value(&self.api.port, cx).trim().parse::<u16>()?;
        ensure!(port >= 1024, "Use a port from 1024 to 65535");
        let password = Zeroizing::new(value(&self.api.password, cx));
        ensure!(
            password.trim() == password.as_str()
                && !password.to_ascii_lowercase().starts_with("bearer "),
            "Use a password without spaces at the edges or a Bearer prefix"
        );
        let server = if rest {
            Server::with_rest(port, &password)?
        } else {
            Server::start(port, &password)?
        };
        self.api.server = Some(server);
        self.open_templates(w, cx);
        self.api.notice = "Listening on this computer only".into();
        self.api.generation = self.api.generation.wrapping_add(1);
        let generation = self.api.generation;
        cx.spawn_in(w, async move |this, cx| {
            loop {
                Timer::after(Duration::from_millis(16)).await;
                if !this
                    .update_in(cx, |d, w, cx| d.poll_api(generation, w, cx))
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        Ok(())
    }

    fn poll_api(&mut self, generation: u64, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if generation != self.api.generation {
            return false;
        }
        let Some(server) = self.api.server.as_ref() else {
            return false;
        };
        if !server.listening() {
            self.api.stop(w, cx);
            self.macro_guard();
            self.api.notice = "Listener closed. Check the local port and restart.".into();
            cx.notify();
            return false;
        }
        if self.api.chat.poll(self.page == "Chat") {
            cx.notify();
        }
        let clients = server.clients();
        if self.api.clients != clients {
            self.api.clients = clients;
            cx.notify();
        }
        if self
            .api
            .close
            .expire(Instant::now(), self.locked || self.page == "Edit")
        {
            cx.notify();
        }
        if self.guard_emitter() {
            cx.notify();
        }
        if self.guard_archive_access() {
            cx.notify();
        }
        let begin = Instant::now();
        for _ in 0..4 {
            let Some(call) = self.api.server.as_ref().and_then(|s| s.rx.try_recv().ok()) else {
                break;
            };
            if Instant::now() >= call.deadline {
                continue;
            }
            if thumbnails::handles(&call.data) {
                self.queue_thumbnail_request(call, w, cx);
                break;
            }
            if archive::handles(&call.data) {
                self.queue_archive_request(call, w, cx);
                break;
            }
            if projects::handles(&call.data) {
                self.queue_project_request(call, w, cx);
                if begin.elapsed() >= Duration::from_millis(3) {
                    break;
                }
                continue;
            }
            let result = if call.data["action"] == "send_chat_message" {
                if self.locked || self.page == "Edit" {
                    Err(anyhow::anyhow!("Operator chat unavailable"))
                } else {
                    self.api
                        .chat
                        .receive(&call.data, call.chat_waiter, self.page == "Chat")
                        .map(|ack| {
                            cx.notify();
                            Some(ack)
                        })
                }
            } else {
                self.dispatch_request(&call.data, Some(call.queued_at()), w, cx)
            };
            let answer = match result {
                Ok(v) => v,
                Err(e) => {
                    // The local log may include backend diagnostics. Do not
                    // expose filesystem paths, credentials or driver errors.
                    self.api.notice = e.to_string().chars().take(180).collect();
                    if self.page == "API" {
                        cx.notify()
                    }
                    let message = if self.locked {
                        "Output locked"
                    } else if self.page == "Edit" {
                        "Editor active"
                    } else {
                        "Unsupported action or invalid target"
                    };
                    Some(
                        json!({"status":if self.locked||self.page=="Edit"{423}else{400},"error":message}),
                    )
                }
            };
            let _ = call.reply.try_send(answer);
            if begin.elapsed() >= Duration::from_millis(3) {
                break;
            }
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn api_request(
        &mut self,
        data: &V,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Option<V>> {
        self.dispatch_request(data, None, w, cx)
    }

    fn dispatch_request(
        &mut self,
        data: &V,
        queued: Option<Instant>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Option<V>> {
        if data["isVariable"] == true {
            return Ok(Some(self.api_variables(data)?));
        }
        let action = command::text(data, "action")?;
        if action.starts_with("get_") {
            let result = if action == "get_slide_thumbnail" {
                self.slide_thumbnail(data, queued.context("Live controller required")?)?
            } else if action == "get_scenes" {
                self.open_scenes(w, cx);
                self.api_scene_list()?
            } else {
                self.query_api(action, data)?
            };
            let mut envelope = json!({"action":action,"data":result});
            // Never mirror arbitrary request fields, especially credentials.
            for field in ["id", "showId", "slideId", "layoutId", "name"] {
                if let Some(v) = data[field].as_str().filter(|s| s.len() <= 256) {
                    envelope[field] = json!(v);
                }
            }
            return Ok(Some(envelope));
        }
        let cmd = command::parse(data, self.project(), self.selection.show)?;
        self.dispatch_api(cmd, queued, w, cx)?;
        self.macros.history.api(action);
        Ok(None)
    }
}
