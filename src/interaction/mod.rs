//! Native audience participation. The host only receives responses, never
//! transport commands. No imported file can start or join a listener.
mod edit;
mod model;
mod transport;
pub(crate) use transport::Transport;
mod view;
mod wire;
use crate::{Desk, Field, Project, V, field, id, json, string, value};
use anyhow::{Context as _, Result, ensure};
use edit::Draft;
use gpui::{AppContext, ClipboardItem, Context, Window};
use gpui_component::input::InputState;
use model::Game;
use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};
use wire::{Peer, Request, Server};

#[derive(Clone, Debug)]
pub(crate) enum Action {
    New,
    Edit(String),
    Remove(String),
    Delete,
    Back,
    Advanced,
    Names(usize),
    Simultaneous,
    Kind(usize),
    Score(usize),
    Nav(usize),
    Add,
    DiscardQuestion,
    Save,
    Host(String),
    Open(usize),
    Close,
    Share,
    Private,
    Enable,
    Start,
    Disconnect,
    Invite,
    Stop,
    Finish,
    Join,
    Check,
    Connect,
    Leave,
    Vote(usize, usize),
    Submit(usize),
    Copy(&'static str),
    Focus(usize),
}
#[derive(Default)]
pub(crate) struct Panel {
    editor: Option<Draft>,
    delete: Option<(String, V)>,
    live: Option<Host>,
    client: Option<Client>,
    login: Option<Login>,
}
struct Login {
    address: Field,
    name: Field,
    reviewed: Option<(Peer, String)>,
}
struct Host {
    key: String,
    game: Game,
    server: Option<Server>,
    consent: bool,
    ending: bool,
    moderator: V,
    fields: V,
    round: u64,
    published: bool,
}
struct Response {
    value: Field,
    selection: BTreeSet<usize>,
}
#[derive(PartialEq)]
enum Exchange {
    Join,
    Poll,
    Answer,
}
#[derive(Default)]
struct Pending(Option<Arc<Exchange>>);
impl Pending {
    fn idle(&self) -> bool {
        self.0.is_none()
    }
    fn begin(&mut self, request: &Request) -> Result<Arc<Exchange>> {
        let kind = match request {
            Request::Join(_) => Exchange::Join,
            Request::Poll => Exchange::Poll,
            Request::Answer(..) => Exchange::Answer,
        };
        // Each request uses a separate bounded TCP connection. A user reply
        // supersedes a read-only poll, never a join or another user reply.
        ensure!(
            self.idle() || (self.0.as_deref() == Some(&Exchange::Poll) && kind == Exchange::Answer),
            "Waiting for host"
        );
        let stamp = Arc::new(kind);
        self.0 = Some(stamp.clone());
        Ok(stamp)
    }
    fn finish(&mut self, stamp: &Arc<Exchange>) -> bool {
        // Check identity even when the next request is another poll. An
        // obsolete success or timeout must not touch the newer request.
        if !self
            .0
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, stamp))
        {
            return false;
        }
        self.0 = None;
        true
    }
}
struct Client {
    identity: Arc<()>,
    peer: Peer,
    snapshot: V,
    inputs: Vec<Response>,
    request: Pending,
    due: Instant,
    error: String,
}
impl Host {
    fn new(key: &str, doc: &V) -> Result<Self> {
        let game = Game::new(doc)?;
        let moderator = game.moderator_view(Instant::now());
        Ok(Self {
            key: key.to_owned(),
            game,
            server: None,
            consent: false,
            ending: false,
            moderator,
            fields: V::Null,
            round: 0,
            published: false,
        })
    }
    fn changed(&mut self, now: Instant) {
        let next = self.game.moderator_view(now);
        if next["inputIndex"] != self.moderator["inputIndex"]
            || next["closed"] != self.moderator["closed"]
        {
            self.round = self.round.wrapping_add(1);
            self.published = false;
        }
        self.moderator = next;
        self.fields = self.game.fields(now);
    }
    fn receive(&mut self, now: Instant) -> bool {
        let tick = self.game.tick(now);
        if tick {
            self.changed(now);
        }
        let Some(server) = &self.server else {
            return tick;
        };
        let game = &mut self.game;
        let round = self.round;
        let updated = server.drain(|id, request| {
            match request {
                Request::Join(name) => game.join(id, &name)?,
                Request::Answer(epoch, v) => {
                    ensure!(round == epoch, "The question changed");
                    game.answer(id, &v, now)?;
                }
                Request::Poll => {}
            }
            let mut view = game.player_view(id, now);
            view["round"] = json!(round);
            Ok(view)
        });
        if updated {
            self.changed(now);
        }
        updated || tick
    }
    fn resolve(&self, key: &str, slot: usize) -> String {
        if !self.published
            && !matches!(
                key,
                "interaction_question"
                    | "interaction_input_options"
                    | "interaction_time"
                    | "interaction_players_count"
            )
        {
            return String::new();
        }
        let v = &self.fields[key];
        if v.is_array() {
            return string(&v[slot]).to_owned();
        }
        if slot == 0 {
            string(v).to_owned()
        } else {
            String::new()
        }
    }
}
impl Client {
    fn accept(&mut self, v: V, w: &mut Window, cx: &mut Context<Desk>) -> Result<()> {
        ensure!(
            v.is_object() && v["joined"] == true && v["round"].is_u64(),
            "The host closed this session"
        );
        let inputs = v["currentInputs"]
            .as_array()
            .context("Malformed question list")?;
        ensure!(
            inputs.len() <= 128
                && inputs.iter().all(|q| q["index"].is_u64()
                    && q["question"].is_string()
                    && q["options"].as_array().is_none_or(|o| o.len() <= 128)),
            "Invalid question"
        );
        if self.snapshot["round"] != v["round"] || self.inputs.len() != inputs.len() {
            // Only text and number questions need native fields.
            self.inputs = inputs
                .iter()
                .map(|_| Response {
                    value: field("", "Your answer", 1, w, cx),
                    selection: Default::default(),
                })
                .collect();
        }
        self.snapshot = v;
        Ok(())
    }
    fn response(&self, i: usize) -> Result<Request> {
        let q = &self.snapshot["currentInputs"][i];
        let form = self.inputs.get(i).context("Question changed")?;
        ensure!(q["canAnswer"] == true, "Question is closed");
        let mut values = vec![];
        for idx in &form.selection {
            let v = q["options"][*idx]["value"]
                .as_str()
                .context("Choice unavailable")?;
            values.push(json!(v));
        }
        ensure!(!values.is_empty(), "Select an option");
        let answer = if q["inputType"] == "checkbox" {
            V::Array(values)
        } else {
            values.remove(0)
        };
        self.request_for(q, answer)
    }
    fn request_for(&self, q: &V, answer: V) -> Result<Request> {
        ensure!(q["canAnswer"] == true, "Question is closed");
        let round = self.snapshot["round"]
            .as_u64()
            .context("No active question")?;
        Ok(Request::Answer(
            round,
            json!({"index":q["index"],"value":answer}),
        ))
    }
}
impl Panel {
    pub(crate) fn sharing(&self) -> bool {
        self.live.as_ref().is_some_and(|h| h.server.is_some())
    }
    fn cancel(&mut self) {
        self.login = None;
        self.editor = None;
        self.delete = None;
        if let Some(h) = &mut self.live {
            h.consent = false;
            h.ending = false;
        }
    }
    pub(crate) fn resolve(&self, key: &str, slot: usize) -> Option<String> {
        let h = self.live.as_ref()?;
        key.starts_with("interaction_")
            .then(|| h.resolve(key, slot))
    }
    pub(crate) fn guard(&mut self, page: bool, locked: bool) {
        if !page || locked {
            self.cancel();
            self.client = None;
        }
        if locked && let Some(h) = &mut self.live {
            h.server = None;
        }
    }
    pub(crate) fn stop(&mut self) {
        *self = Self::default();
    }
}
impl Desk {
    fn exchange_answer(
        &mut self,
        req: Request,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let c = self.interaction.client.as_mut().context("No session")?;
        let stamp = c.request.begin(&req)?;
        let peer = c.peer.clone();
        let work = cx
            .background_executor()
            .spawn(async move { peer.send(req) });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |d, w, cx| {
                let Some(c) = d.interaction.client.as_mut() else {
                    return;
                };
                if !c.request.finish(&stamp) {
                    return;
                }
                match result.and_then(|v| c.accept(v, w, cx)) {
                    Ok(()) => {
                        if *stamp != Exchange::Poll || c.error == "Unable to reach host" {
                            c.error.clear();
                        }
                        c.due = Instant::now() + Duration::from_millis(950);
                    }
                    Err(_) => {
                        if c.snapshot.is_null() {
                            d.interaction.client = None;
                            d.status = "Could not join. Check the invitation and name.".into();
                        } else {
                            c.error = if *stamp == Exchange::Answer {
                                "Response was not accepted. Check the question and try again."
                            } else {
                                "Unable to reach host"
                            }
                            .into();
                            c.due = Instant::now() + Duration::from_secs(3);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    pub(crate) fn interaction_tick(&mut self) -> bool {
        if self.locked {
            return false;
        }
        let now = Instant::now();
        if self
            .interaction
            .live
            .as_mut()
            .is_some_and(|h| h.receive(now))
        {
            self.refresh_feed_values();
            return true;
        }
        false
    }
    fn save_interactions(&mut self, project: Project) {
        self.checkpoint();
        self.selection.project = project;
        self.writer.enqueue(self.project());
        self.interaction.cancel();
    }
    fn connect_player(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        peer: Peer,
        name: String,
    ) -> Result<()> {
        let identity = Arc::new(());
        self.interaction.client = Some(Client {
            peer,
            identity: identity.clone(),
            snapshot: V::Null,
            inputs: vec![],
            request: Pending::default(),
            due: Instant::now(),
            error: String::new(),
        });
        self.exchange_answer(Request::Join(name), w, cx)?;
        cx.spawn_in(w, async move |this, cx| {
            loop {
                gpui::Timer::after(Duration::from_millis(260)).await;
                let again = this
                    .update_in(cx, |d, w, cx| {
                        let Some(c) = &d.interaction.client else {
                            return false;
                        };
                        if !Arc::ptr_eq(&identity, &c.identity) {
                            return false;
                        }
                        if c.request.idle() && c.due <= Instant::now() {
                            let _ = d.exchange_answer(Request::Poll, w, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !again {
                    return;
                }
            }
        })
        .detach();
        Ok(())
    }
    pub(crate) fn interaction_command(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        ensure!(
            !self.locked && self.page == "Interaction",
            "Open Interactions and unlock output"
        );
        let p = &mut self.interaction;
        let kind = match &a {
            Edit(_) => 0,
            Host(_) => 1,
            _ => 2,
        };
        match a {
            Back => p.cancel(),
            New => p.editor = Some(Draft::open(id(), None, w, cx)?),
            Edit(key) | Host(key) | Remove(key) => {
                let doc = edit::store(&self.selection.project)
                    .get(&key)
                    .context("Interaction is missing")?
                    .clone();
                match kind {
                    0 => p.editor = Some(Draft::open(key, Some(doc), w, cx)?),
                    1 => {
                        ensure!(p.live.is_none(), "End the current interaction first");
                        p.live = Some(self::Host::new(&key, &doc)?);
                        self.refresh_feed_values();
                    }
                    _ => p.delete = Some((key, doc)),
                }
            }
            Delete => {
                let (key, old) = p.delete.take().context("Confirm removal first")?;
                let project = edit::update(self.project(), &key, Some(&old), None)?;
                self.save_interactions(project);
            }
            Advanced | Names(_) | Simultaneous | Save | Kind(_) | Score(_) | Nav(_) | Add
            | DiscardQuestion => {
                let d = p.editor.as_mut().context("Open the editor")?;
                let mut next = d.index;
                match a {
                    Advanced => d.advanced = !d.advanced,
                    Names(n) => d.names = n.min(2),
                    Simultaneous => d.simultaneous = !d.simultaneous,
                    Kind(n) => d.ty = n.min(4),
                    Score(n) => d.score = n.min(2),
                    Save => {
                        d.apply(cx)?;
                        let project = edit::update(
                            &self.selection.project,
                            &d.key,
                            d.old.as_ref(),
                            Some(d.doc.clone()),
                        )?;
                        self.save_interactions(project);
                        return Ok(());
                    }
                    Add => {
                        d.apply(cx)?;
                        let list = d.doc["inputs"].as_array_mut().unwrap();
                        ensure!(list.len() < 128, "Up to 128 questions");
                        next = list.len();
                        list.push(
                            json!({"type":"multi_choice","inputType":"buttons","question":""}),
                        );
                    }
                    Nav(idx) => {
                        d.apply(cx)?;
                        ensure!(d.doc["inputs"].get(idx).is_some(), "No question here");
                        next = idx;
                    }
                    DiscardQuestion => {
                        let list = d.doc["inputs"].as_array_mut().unwrap();
                        ensure!(list.len() > 1, "Keep at least one question");
                        list.remove(next);
                        next = next.min(list.len() - 1);
                    }
                    _ => {}
                }
                if matches!(a, Nav(_) | Add | DiscardQuestion) {
                    p.editor = p.editor.take().map(|e| e.load(next, w, cx));
                }
            }
            Open(_) | Focus(_) | Close | Private | Share | Enable | Start | Disconnect | Invite
            | Stop | Finish => {
                let h = p.live.as_mut().context("Start an interaction first")?;
                let now = Instant::now();
                match a {
                    Open(index) => {
                        h.game.start(index, now)?;
                        h.round = h.round.wrapping_add(1);
                        h.published = false;
                    }
                    Close => h.game.close(now),
                    Focus(i) => {
                        h.game.focus(i)?;
                        h.published = false;
                    }
                    Share => {
                        ensure!(
                            h.moderator["revealed"] == true,
                            "Close the question before revealing results"
                        );
                        h.published = true;
                    }
                    Private => h.published = false,
                    Enable => h.consent = true,
                    Start if h.consent => {
                        ensure!(h.server.is_none(), "LAN already enabled");
                        h.server = Some(Server::start()?);
                        h.consent = false;
                    }
                    Invite => {
                        let invite = &h.server.as_ref().context("Start LAN first")?.invite;
                        cx.write_to_clipboard(ClipboardItem::new_string(invite.clone()));
                    }
                    Disconnect => h.server = None,
                    Stop => h.ending = true,
                    Finish if h.ending => {
                        p.stop();
                        self.refresh_feed_values();
                        return Ok(());
                    }
                    _ => {}
                }
                h.changed(now);
                self.refresh_feed_values();
            }
            Copy(k) => cx.write_to_clipboard(ClipboardItem::new_string(format!("{{{k}}}"))),
            Join => {
                p.login = Some(Login {
                    address: cx.new(|cx| {
                        InputState::new(w, cx)
                            .placeholder("Paste invitation")
                            .masked(true)
                            .validate(|s, _| s.len() < 256)
                    }),
                    name: field("", "Participant name", 1, w, cx),
                    reviewed: None,
                })
            }
            Check => {
                let f = p.login.as_mut().context("Enter the invitation first")?;
                let peer = Peer::parse(value(&f.address, cx).trim())?;
                let name = value(&f.name, cx);
                ensure!(name.len() <= 128, "Name is too long");
                f.reviewed = Some((peer, name));
            }
            Connect => {
                let (peer, name) = p
                    .login
                    .take()
                    .and_then(|l| l.reviewed)
                    .context("Check the host before connecting")?;
                self.connect_player(w, cx, peer, name)?;
            }
            Leave => p.client = None,
            Vote(i, j) => {
                let c = p.client.as_mut().context("Join first")?;
                let q = &c.snapshot["currentInputs"][i];
                let form = c.inputs.get_mut(i).context("Missing prompt")?;
                ensure!(
                    q["canAnswer"] == true && q["options"].get(j).is_some(),
                    "Voting has closed"
                );
                if q["inputType"] != "checkbox" {
                    form.selection.clear();
                }
                if !form.selection.insert(j) {
                    form.selection.remove(&j);
                }
            }
            Submit(i) => {
                let c = p.client.as_ref().context("Join first")?;
                let q = &c.snapshot["currentInputs"][i];
                let req = if q["type"] == "multi_choice" {
                    c.response(i)?
                } else {
                    let s = value(&c.inputs.get(i).context("Question changed")?.value, cx);
                    let v = if q["type"] == "number" {
                        json!(
                            s.trim()
                                .parse::<f64>()
                                .ok()
                                .filter(|n| n.is_finite())
                                .context("Enter a number")?
                        )
                    } else {
                        json!(s.trim())
                    };
                    c.request_for(q, v)?
                };
                self.exchange_answer(req, w, cx)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cmd;
    fn sample() -> V {
        json!({"name":"Meeting poll","inputs":[{"type":"multi_choice","inputType":"buttons","question":"Where next?","options":[{"value":"Hall","isAnswer":true},{"value":"Garden"}]}]})
    }
    fn answer() -> Request {
        Request::Answer(7, json!({"index": 2, "value": "Garden"}))
    }

    #[test]
    fn submit_preempts_a_poll_without_permitting_duplicate_writes() {
        let mut pending = Pending::default();
        let poll = pending.begin(&Request::Poll).unwrap();
        assert!(pending.begin(&Request::Poll).is_err());
        let submitted = pending.begin(&answer()).unwrap();
        assert!(!pending.finish(&poll), "Earlier poll cleared the answer");
        assert!(pending.begin(&answer()).is_err());
        assert!(pending.begin(&Request::Poll).is_err());
        assert!(pending.finish(&submitted));
        assert!(pending.idle());
    }

    #[test]
    fn stale_poll_cannot_overwrite_a_receipt_or_finish_a_later_poll() {
        let mut pending = Pending::default();
        let stale = pending.begin(&Request::Poll).unwrap();
        let submitted = pending.begin(&answer()).unwrap();
        assert!(pending.finish(&submitted));
        assert!(!pending.finish(&stale));
        let current = pending.begin(&Request::Poll).unwrap();
        assert!(!pending.finish(&stale));
        assert!(!pending.finish(&submitted));
        assert!(!pending.idle());
        assert!(pending.finish(&current));
    }

    #[test]
    fn joining_is_exclusive_and_old_session_replies_are_ignored() {
        let mut prior = Pending::default();
        let old = prior.begin(&Request::Join("Alex".into())).unwrap();
        let mut pending = Pending::default();
        let joined = pending.begin(&Request::Join("Alex".into())).unwrap();
        assert!(!pending.finish(&old));
        assert!(pending.begin(&Request::Poll).is_err());
        assert!(pending.begin(&answer()).is_err());
        assert!(pending.begin(&Request::Join("Alex".into())).is_err());
        assert!(pending.finish(&joined));
        assert!(pending.begin(&Request::Poll).is_ok());
    }

    #[test]
    fn project_changes_preserve_unknown_metadata_without_persisting_participants() {
        let original = Project::empty();
        let mut doc = sample();
        doc["other"] = json!("kept");
        doc["lastConnection"] = json!({"secret":"discard"});
        let p = edit::update(&original, "a", None, Some(doc.clone())).unwrap();
        let stored = &edit::store(&p)["a"];
        assert!(stored["lastConnection"].is_null());
        assert_eq!(stored["other"], "kept");
        assert!(edit::update(&p, "a", Some(&doc), None).is_err());
        assert!(edit::store(&edit::update(&p, "a", Some(stored), None).unwrap())["a"].is_null());
    }
    #[test]
    fn isolated_participant_cannot_publish_results_or_submit_previous_question() {
        let mut h = Host::new("quiz", &sample()).unwrap();
        let now = Instant::now();
        h.game.start(0, now).unwrap();
        h.changed(now);
        let server = Server::bind("127.0.0.1".parse().unwrap()).unwrap();
        let peer = Peer::parse(&server.invite).unwrap();
        h.server = Some(server);
        let mut ask = |request| {
            let p = peer.clone();
            let thread = std::thread::spawn(move || p.send(request));
            let start = Instant::now();
            while !thread.is_finished() {
                assert!(start.elapsed() < Duration::from_secs(6));
                h.receive(Instant::now());
                std::thread::sleep(Duration::from_millis(4));
            }
            thread.join().unwrap()
        };
        let initial = ask(Request::Join("Taylor".into())).unwrap();
        assert!(!initial.to_string().contains("isAnswer"));
        let round = initial["round"].as_u64().unwrap();
        let response = json!({"index":0,"value":"Hall"});
        assert!(ask(Request::Answer(round + 1, response.clone())).is_err());
        assert_eq!(
            ask(Request::Answer(round, response)).unwrap()["currentInputs"][0]["answered"],
            true
        );
        h.game.close(Instant::now());
        h.changed(Instant::now());
        assert_eq!(h.resolve("interaction_players", 0), "");
        assert_eq!(h.resolve("interaction_answer", 0), "");
        h.published = true;
        assert_eq!(h.resolve("interaction_players", 0), "Taylor");
        assert_eq!(h.resolve("interaction_option_percentages", 1), "100%");
    }
    impl Desk {
        pub(crate) fn exercise_interaction(
            &mut self,
            step: usize,
            w: &mut Window,
            cx: &mut Context<Self>,
        ) {
            use Action::*;
            let op = Cmd::Interaction;
            let label = "{interaction_answer?Hidden}";
            match step {
                0 => {
                    self.handle(Cmd::Page("Interaction"), w, cx);
                    self.handle(op(New), w, cx);
                    let draft = self.interaction.editor.as_mut().unwrap();
                    draft.key = "poll".into();
                    for (field, text) in [
                        (&draft.title, "Survey"),
                        (&draft.prompt, "Where next?"),
                        (&draft.options, "*Hall\nGarden"),
                    ] {
                        field.update(cx, |f, cx| f.set_value(text, w, cx));
                    }
                }
                1 => {
                    self.handle(op(Save), w, cx);
                    assert_eq!(
                        edit::store(self.project())["poll"]["name"],
                        "Survey",
                        "{}",
                        self.status
                    );
                    self.handle(op(Host("poll".into())), w, cx);
                    self.handle(op(Enable), w, cx);
                    assert!(!self.interaction.sharing());
                }
                2 => {
                    self.handle(op(Back), w, cx);
                    self.handle(op(Open(0)), w, cx);
                    let h = self.interaction.live.as_mut().unwrap();
                    h.game.join("demo", "Robin").unwrap();
                    h.game
                        .answer("demo", &json!({"index":0,"value":"Hall"}), Instant::now())
                        .unwrap();
                    h.changed(Instant::now());
                    assert_eq!(self.dynamic_text("{interaction_question}"), "Where next?");
                    assert_eq!(self.dynamic_text(label), "Hidden");
                }
                3 => {
                    self.handle(op(Close), w, cx);
                    assert_eq!(self.dynamic_text(label), "Hidden");
                }
                4 => {
                    self.handle(op(Share), w, cx);
                    assert_eq!(self.dynamic_text(label), "Hall");
                }
                5 => {
                    self.handle(op(Private), w, cx);
                    assert_eq!(self.dynamic_text(label), "Hidden");
                    self.handle(op(Stop), w, cx);
                }
                _ => {
                    self.handle(op(Finish), w, cx);
                    self.handle(op(Remove("poll".into())), w, cx);
                    self.handle(op(Delete), w, cx);
                    assert!(edit::store(self.project())["poll"].is_null());
                    self.handle(Cmd::Page("Show"), w, cx);
                }
            }
        }
    }
}
