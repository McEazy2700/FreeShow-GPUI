//! Native GPUI client. The network worker never blocks rendering or retries a
//! transport command after a failed response (the host may have accepted it).
mod freeshow;
use crate::remote::Action;
use crate::{col, row};
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use gpui_component::{
    Root,
    input::{Input, InputState},
};
use serde::Deserialize;
use std::{
    io::{Read, Write},
    net::{SocketAddrV4, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};

#[derive(Default, Debug, Clone, PartialEq, Deserialize)]
struct State {
    navigator: Option<u64>,
    #[serde(skip)]
    entries: Arc<Vec<crate::remote::navigator::Entry>>,
    current: Option<String>,
    next: Option<String>,
    timer: String,
    locked: bool,
    #[serde(default)]
    text_hidden: bool,
    group: Option<String>,
    next_group: Option<String>,
    slide: Option<usize>,
    #[serde(default)]
    background_hidden: bool,
}

struct Endpoint {
    address: SocketAddrV4,
    token: String,
}

impl Endpoint {
    fn parse(raw: &str) -> Result<Self> {
        let (host, token) = raw
            .trim()
            .strip_prefix("http://")
            .and_then(|s| s.split_once('/'))
            .context("Paste the address shown by the host")?;
        let address = host
            .parse::<SocketAddrV4>()
            .context("Expected a local IPv4 address and port")?;
        ensure!(
            address.port() != 0 && (address.ip().is_private() || address.ip().is_loopback()),
            "Use a private network"
        );
        ensure!(
            token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid session key"
        );
        Ok(Self {
            address,
            token: token.to_owned(),
        })
    }
    fn request(&self, action: Option<Action>) -> Result<Vec<u8>> {
        let (method, path) = match action {
            Some(Action::Take(v, i)) => return self.exchange("POST", &format!("take/{v}/{i}")),
            None => ("GET", "state"),
            Some(Action::First) => ("POST", "first"),
            Some(Action::Last) => ("POST", "last"),
            Some(Action::Text) => ("POST", "text"),
            Some(Action::Next) => ("POST", "next"),
            Some(Action::Previous) => ("POST", "previous"),
            Some(Action::Clear) => ("POST", "clear"),
            Some(Action::PreviousGroup) => ("POST", "previous-group"),
            Some(Action::NextGroup) => ("POST", "next-group"),
            Some(Action::Background) => ("POST", "background"),
        };
        self.exchange(method, path)
    }
    fn exchange(&self, method: &str, path: &str) -> Result<Vec<u8>> {
        let timeout = Duration::from_millis(900);
        let mut stream = TcpStream::connect_timeout(&self.address.into(), timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        let req = format!(
            "{method} /{}/{path} HTTP/1.1\r\nHost: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            self.token, self.address
        );
        stream.write_all(req.as_bytes())?;
        let mut bytes = Vec::with_capacity(1024);
        stream.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 1024 * 1024, "Oversize host response");
        ensure!(
            bytes.starts_with(b"HTTP/1.1 200 "),
            "Session unavailable. Check the host address."
        );
        let pos = bytes
            .windows(4)
            .position(|p| p == b"\r\n\r\n")
            .context("Incomplete response")?;
        Ok(bytes.split_off(pos + 4))
    }
    fn load(&self, previous: &mut State) -> Result<State> {
        let mut next = self.state()?;
        if let Some(v) = next.navigator {
            if previous.navigator == Some(v) {
                next.entries = previous.entries.clone();
            } else {
                let entries: Vec<crate::remote::navigator::Entry> =
                    serde_json::from_slice(&self.exchange("GET", &format!("list/{v}"))?)?;
                ensure!(
                    entries.len() <= 5000
                        && entries
                            .iter()
                            .all(|e| e.index < 5000 && e.caption.len() < 512),
                    "Invalid slide list"
                );
                next.entries = Arc::new(entries);
            }
        }
        *previous = next.clone();
        Ok(next)
    }
    fn state(&self) -> Result<State> {
        Ok(serde_json::from_slice(&self.request(None)?)?)
    }
}
type Update = std::result::Result<State, String>;
struct Queued {
    action: Action,
    revision: Option<u64>,
    created: Instant,
}
struct Connection {
    send: SyncSender<Queued>,
    latest: Arc<Mutex<Option<Update>>>,
    stopped: Arc<AtomicBool>,
}
impl Drop for Connection {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}
impl Connection {
    fn new(host: Endpoint) -> Self {
        let (send, rx) = sync_channel::<Queued>(4);
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let latest = Arc::new(Mutex::new(None));
        let out = latest.clone();
        std::thread::spawn(move || {
            let mut command = None;
            let mut previous = State::default();
            while !stop.load(Ordering::Acquire) {
                let result = (|| -> Result<_> {
                    if let Some(action) = command {
                        host.request(Some(action))?;
                    }
                    host.load(&mut previous)
                })()
                .map_err(|e| e.to_string());
                let failed = result.is_err();
                *out.lock().unwrap() = Some(result);
                if failed {
                    break;
                }
                command = match rx.recv_timeout(Duration::from_millis(350)) {
                    Ok(q) => Some(q.action),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
            }
        });
        Self {
            send,
            latest,
            stopped,
        }
    }
    fn enqueue(&self, action: Action, revision: Option<u64>) -> Result<()> {
        self.send
            .try_send(Queued {
                action,
                revision,
                created: Instant::now(),
            })
            .map_err(|_| anyhow::anyhow!("Remote busy"))
    }
}
struct Controller {
    original: bool,
    password: Entity<InputState>,
    browsing: bool,
    focus: FocusHandle,
    input: Entity<InputState>,
    connection: Option<Connection>,
    state: Option<State>,
    status: String,
}
pub fn open(cx: &mut App) -> Result<()> {
    let bounds = Bounds::centered(None, size(px(530.), px(530.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(420.), px(350.))),
            ..Default::default()
        },
        |w, cx| {
            #[cfg(target_os = "linux")]
            crate::x11::ensure_first_frame(w, cx);
            w.set_window_title("FreeShow • Remote");
            let view = cx.new(|cx| Controller {
                original: false,
                password: Controller::password(w, cx),
                browsing: false,
                focus: cx.focus_handle(),
                input: cx.new(|cx| InputState::new(w, cx).placeholder("Paste host address")),
                connection: None,
                state: None,
                status: String::new(),
            });
            cx.new(|cx| Root::new(view, w, cx))
        },
    )?;
    Ok(())
}
impl Controller {
    fn password(w: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        cx.new(|cx| {
            InputState::new(w, cx)
                .masked(true)
                .placeholder("Remote password if required")
                .validate(|s, _| s.len() <= 4096 && !s.chars().any(char::is_control))
        })
    }
    fn change_mode(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.connection.is_some() {
            return;
        }
        self.original = !self.original;
        self.status.clear();
        let hint = if self.original {
            "Private IP and port, e.g. 192.168.1.10:5510"
        } else {
            "Paste host address"
        };
        self.input = cx.new(|cx| InputState::new(w, cx).placeholder(hint));
        self.password = Self::password(w, cx);
        w.focus(&self.focus);
        cx.notify();
    }
    fn connect(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<Connection> {
        let value = self.input.read(cx).value();
        if !self.original {
            return Ok(Connection::new(Endpoint::parse(value.as_str())?));
        }
        let password = zeroize::Zeroizing::new(self.password.read(cx).value().to_string());
        // Replace the whole input, including its editing history.
        self.password = Self::password(w, cx);
        freeshow::connect(value.as_str(), password)
    }
    fn toggle(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.state = None;
        self.browsing = false;
        self.status.clear();
        if self.connection.take().is_none() {
            match self.connect(w, cx) {
                Ok(conn) => {
                    w.focus(&self.focus);
                    let latest = conn.latest.clone();
                    self.connection = Some(conn);
                    self.status = "Connecting…".into();
                    cx.spawn(async move |this, cx| {
                        loop {
                            Timer::after(Duration::from_millis(80)).await;
                            if !this
                                .update(cx, |d, cx| {
                                    if !d
                                        .connection
                                        .as_ref()
                                        .is_some_and(|c| Arc::ptr_eq(&latest, &c.latest))
                                    {
                                        return false;
                                    }
                                    if let Some(result) = latest.lock().unwrap().take() {
                                        match result {
                                            Ok(next) if d.state.as_ref() == Some(&next) => {
                                                return true;
                                            }
                                            Ok(next) => {
                                                if next.navigator
                                                    != d.state.as_ref().and_then(|s| s.navigator)
                                                {
                                                    d.browsing = false;
                                                }
                                                d.state = Some(next);
                                                d.status.clear();
                                            }
                                            Err(e) => {
                                                d.connection = None;
                                                d.state = None;
                                                d.status = e;
                                            }
                                        }
                                        cx.notify();
                                    }
                                    d.connection.is_some()
                                })
                                .unwrap_or(false)
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                }
                Err(e) => self.status = e.to_string(),
            }
        }
        cx.notify();
    }
    fn send(&mut self, action: Action, cx: &mut Context<Self>) {
        if let Some(conn) = &self.connection
            && self.state.as_ref().is_some_and(|s| !s.locked)
            && conn
                .enqueue(action, self.state.as_ref().and_then(|s| s.navigator))
                .is_err()
        {
            self.status = "Remote busy".into();
            cx.notify();
        }
    }
}
impl Render for Controller {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.connection.is_some();
        let live = self.state.as_ref();
        let enabled = live.is_some_and(|s| !s.locked);
        let original = self.original;
        let navigate = enabled && (!original || live.is_some_and(|s| !s.entries.is_empty()));
        let btn = |id: &'static str| {
            div()
                .id(id)
                .px_3()
                .py_2()
                .bg(rgb(0x383844))
                .hover(|b| b.bg(rgb(0x555560)))
                .cursor_pointer()
                .child(id)
        };
        let mut top = row().gap_2();
        if !connected {
            top = top.child(div().flex_1().child(Input::new(&self.input)));
        } else {
            top = top
                .child(
                    div()
                        .flex_1()
                        .child(if live.is_some_and(|s| s.locked) {
                            "Output locked"
                        } else if original {
                            "FreeShow Remote"
                        } else {
                            "FreeShow • Remote"
                        })
                        .truncate(),
                )
                .child(
                    div()
                        .max_w(px(120.))
                        .truncate()
                        .child(live.map(|s| s.timer.clone()).unwrap_or_default()),
                );
        }
        if live.is_some_and(|s| !s.entries.is_empty()) {
            top = top.child(btn(if self.browsing { "Live" } else { "Slides" }).on_click(
                cx.listener(|d, _, _, cx| {
                    d.browsing = !d.browsing;
                    cx.notify();
                }),
            ));
        }
        top = top.child(
            btn(if connected { "Disconnect" } else { "Connect" })
                .on_click(cx.listener(|d, _, w, cx| d.toggle(w, cx))),
        );
        if self.browsing
            && let Some(state) = live
            && let Some(version) = state.navigator
        {
            let entries = state.entries.clone();
            return col()
                .size_full()
                .p_4()
                .gap_3()
                .bg(rgb(0x181820))
                .text_color(rgb(0xffffff))
                .track_focus(&self.focus)
                .child(top)
                .child(div().text_color(rgb(0xbcbccd)).child(if enabled {
                    "Choose a slide to take it live"
                } else {
                    "Output locked • View only"
                }))
                .child(
                    uniform_list(
                        "remote.cues",
                        entries.len(),
                        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|i| {
                                    let entry = &entries[i];
                                    let index = entry.index;
                                    div()
                                        .id(("remote.cue", i))
                                        .w_full()
                                        .h(px(42.))
                                        .px_3()
                                        .flex()
                                        .items_center()
                                        .bg(rgb(if i % 2 == 0 { 0x30313c } else { 0x282932 }))
                                        .opacity(if enabled { 1. } else { 0.45 })
                                        .hover(|d| d.bg(rgb(0x4b3853)))
                                        .cursor_pointer()
                                        .child(div().truncate().child(format!(
                                            "{}    {}",
                                            index + 1,
                                            entry.caption
                                        )))
                                        .on_click(cx.listener(move |d, _, _, cx| {
                                            if d.state.as_ref().is_some_and(|s| {
                                                s.navigator == Some(version) && !s.locked
                                            }) {
                                                d.send(Action::Take(version, index), cx);
                                                d.browsing = false;
                                                cx.notify();
                                            }
                                        }))
                                })
                                .collect()
                        }),
                    )
                    .flex_1(),
                )
                .into_any_element();
        }
        col().size_full().p_4().gap_3().bg(rgb(0x181820)).text_color(rgb(0xffffff)).track_focus(&self.focus)
            .on_key_down(cx.listener(|d,e:&KeyDownEvent,w,cx|{
                if !d.focus.is_focused(w){return;}
                match e.keystroke.key.as_str(){
                    "home"=>d.send(Action::First,cx),"end"=>d.send(Action::Last,cx),"b" if !d.original=>d.send(Action::Text,cx),"right"|"space"=>d.send(Action::Next,cx),"left"=>d.send(Action::Previous,cx),"f1"=>d.send(Action::Clear,cx),_=>{}}
            }))
            .child(top)
            .when(!connected,|x|x.child(row().gap_2()
                .when(original,|r|r.child(div().flex_1().child(Input::new(&self.password))))
                .child(btn(if original{"Use LAN invite"}else{"Use FreeShow Remote"}).on_click(cx.listener(|d,_,w,cx|d.change_mode(w,cx))))))
            .when(!self.status.is_empty(),|x|x.child(self.status.clone()))
            .child(col().id("remote.text").overflow_y_scroll().flex_1().gap_4().justify_center()
                .child(div().text_size(px(25.)).line_height(px(32.)).child(live.and_then(|s|s.current.clone()).unwrap_or_else(||if connected{
                    if original && live.is_some(){ "No slide text".into() } else { "".into() }
                }else if original{
                    "FreeShow Remote • Socket.IO\nUse only a trusted local network. Your password and slide text travel without encryption.".into()
                }else{"On the presenting computer, start the LAN remote in Functions and copy its address.".into()})))
                .when_some(live.and_then(|s|s.next.clone()), |d,s|d.child(div().text_color(rgb(0xbcbccd)).child(format!("Next   {s}")))))
            .when_some(live,|d,s|{
                let mut caption=s.group.clone().unwrap_or_default();
                if let Some(n)=s.slide {caption=if caption.is_empty(){format!("Slide {n}")}else{format!("Slide {n}  •  {caption}")};}
                if let Some(next)=s.next_group.as_ref().filter(|next|Some(*next)!=s.group.as_ref()) {
                    caption.push_str(&format!("   →   {next}"));
                }
                d.child(div().text_color(rgb(0xfa59ae)).truncate().child(caption))
            })
            .when(original && connected,|x|x.child(row().gap_1().justify_between().flex_wrap().children(
                [("First",Action::First),("‹ Group",Action::PreviousGroup),("Group ›",Action::NextGroup),("Last",Action::Last)]
                    .map(|(name,a)|btn(name).opacity(if navigate{1.}else{0.4}).on_click(cx.listener(move|d,_,_,cx|if navigate{d.send(a,cx)}))))))
            .when(!original,|x|x
            .child(row().gap_2().justify_between().flex_wrap().children([("‹ Group",Action::PreviousGroup),(if live.is_some_and(|s|s.background_hidden){"Show media"}else{"Hide media"},Action::Background),("Group ›",Action::NextGroup)].map(|(name,a)|btn(name).opacity(if enabled{1.}else{0.4}).on_click(cx.listener(move|d,_,_,cx|d.send(a,cx))))))
            .child(row().gap_2().justify_between().children([("First",Action::First),(if live.is_some_and(|s|s.text_hidden){"Show text"}else{"Hide text"},Action::Text),("Last",Action::Last)].map(|(name,a)|btn(name).opacity(if enabled{1.}else{0.4}).on_click(cx.listener(move|d,_,_,cx|d.send(a,cx))))))
            )
            .when(!original || connected, |x|x.child(row().gap_2().justify_between().children([("Previous",Action::Previous),("Clear",Action::Clear),("Next",Action::Next)].map(|(name,a)|btn(name).opacity(if enabled{1.}else{0.4}).on_click(cx.listener(move|d,_,_,cx|d.send(a,cx))))))
            )
        .into_any_element()
    }
}

#[cfg(test)]
pub(crate) struct TestClient(Connection, Option<u64>);
#[cfg(test)]
pub(crate) fn upstream_test_client(
    address: std::net::SocketAddr,
    password: &str,
) -> Result<TestClient> {
    Ok(TestClient(
        freeshow::connect(
            &address.to_string(),
            zeroize::Zeroizing::new(password.into()),
        )?,
        None,
    ))
}
#[cfg(test)]
impl TestClient {
    pub(crate) fn poll(
        &mut self,
    ) -> Option<std::result::Result<(Option<usize>, String, usize, bool), String>> {
        let next = self.0.latest.lock().unwrap().take()?;
        Some(next.map(|s| {
            self.1 = s.navigator;
            (
                s.slide,
                s.current.unwrap_or_default(),
                s.entries.len(),
                s.locked,
            )
        }))
    }
    pub(crate) fn send(&self, action: Action) -> Result<()> {
        self.0.enqueue(action, self.1)
    }
}
#[cfg(test)]
mod tests {
    use super::{Action, Endpoint};
    use crate::{remote::Remote, screen::Screen, show::Project};
    #[test]
    fn shared_list_is_opt_in_bounded_to_one_revision_and_excludes_private_messages() {
        use std::sync::Arc;
        let server = Remote::bind("127.0.0.1".parse().unwrap()).unwrap();
        let host = Endpoint::parse(&server.url).unwrap();
        let mut show = crate::show::Show::new(
            "Gathering",
            &[("A", "First"), ("B", "SECRET"), ("C", "Third")],
        );
        Arc::make_mut(&mut show.cues[0]).notes = "PRIVATE".into();
        Arc::make_mut(&mut show.cues[1]).disabled = true;
        let show = Arc::new(show);
        let live = Screen::default();
        server.publish(&live, false);
        let mut snapshot = super::State::default();
        assert!(host.load(&mut snapshot).unwrap().entries.is_empty());
        server.toggle_list(&show).unwrap();
        server.publish(&live, false);
        let state = host.load(&mut snapshot).unwrap();
        let revision = state.navigator.unwrap();
        assert_eq!(state.entries.len(), 2);
        assert_eq!(state.entries[0].caption, "A • First");
        assert_eq!(state.entries[1].index, 2);
        let old = state.entries;
        assert!(Arc::ptr_eq(
            &old,
            &host.load(&mut snapshot).unwrap().entries
        ));
        assert!(!server.permits(revision, 1, &show));
        assert!(server.permits(revision, 2, &show));
        host.request(Some(Action::Take(revision, 2))).unwrap();
        assert_eq!(
            server
                .rx
                .recv_timeout(std::time::Duration::from_secs(1))
                .unwrap(),
            Action::Take(revision, 2)
        );
        server.publish(&live, true);
        assert!(host.request(Some(Action::Take(revision, 2))).is_err());
        server.publish(&live, false);
        let edited = Arc::new((*show).clone());
        assert!(!server.permits(revision, 2, &edited));
        server.reconcile(&edited);
        assert!(!server.sharing());
        assert!(!server.permits(revision, 2, &show));
        assert!(host.request(Some(Action::Take(revision, 2))).is_err());
        assert_eq!(
            host.exchange("GET", &format!("list/{revision}")).unwrap(),
            b"[]"
        );
        assert!(server.rx.try_recv().is_err());
    }
    #[test]
    fn native_client_exchanges_state_and_commands() {
        let server = Remote::bind("127.0.0.1".parse().unwrap()).unwrap();
        let mut s = Screen::default();
        let p = Project::example();
        s.take(&p.shows[0], 0);
        server.publish(&s, false);
        let host = Endpoint::parse(&server.url).unwrap();
        let snapshot = host.state().unwrap();
        assert_eq!(snapshot.slide, Some(1));
        assert_eq!(
            snapshot.next_group,
            s.next.as_ref().map(|c| c.group.clone())
        );
        assert_eq!(snapshot.current.unwrap(), s.current.as_ref().unwrap().text);
        assert_eq!(snapshot.next.unwrap(), s.next.as_ref().unwrap().text);
        for action in [
            Action::Previous,
            Action::Next,
            Action::First,
            Action::Text,
            Action::Last,
            Action::PreviousGroup,
            Action::NextGroup,
            Action::Background,
            Action::Clear,
        ] {
            host.request(Some(action)).unwrap();
            assert_eq!(server.rx.try_recv(), Ok(action));
        }
        server.publish(&s, true);
        assert!(host.state().unwrap().locked);
    }
    #[test]
    fn accepts_only_private_numeric_endpoints() {
        for address in [
            "http://example.org:44",
            "http://192.0.2.14:8888",
            "http://127.0.0.1:0",
            "file:///path",
        ] {
            assert!(Endpoint::parse(&format!("{address}/{}", "a".repeat(32))).is_err());
        }
    }
}
