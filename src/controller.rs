//! Native GPUI client. The network worker never blocks rendering or retries a
//! transport command after a failed response (the host may have accepted it).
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
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    time::Duration,
};

#[derive(Default, Debug, Clone, PartialEq, Deserialize)]
struct State {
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
        let timeout = Duration::from_millis(900);
        let mut stream = TcpStream::connect_timeout(&self.address.into(), timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        let (method, path) = match action {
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
    fn state(&self) -> Result<State> {
        Ok(serde_json::from_slice(&self.request(None)?)?)
    }
}
type Update = std::result::Result<State, String>;
struct Connection {
    send: SyncSender<Action>,
    latest: Arc<Mutex<Option<Update>>>,
}
impl Connection {
    fn new(host: Endpoint) -> Self {
        let (send, rx) = sync_channel(4);
        let latest = Arc::new(Mutex::new(None));
        let out = latest.clone();
        std::thread::spawn(move || {
            let mut command = None;
            loop {
                let result = (|| -> Result<_> {
                    if let Some(action) = command {
                        host.request(Some(action))?;
                    }
                    host.state()
                })()
                .map_err(|e| e.to_string());
                let failed = result.is_err();
                *out.lock().unwrap() = Some(result);
                if failed {
                    break;
                }
                command = match rx.recv_timeout(Duration::from_millis(350)) {
                    Ok(action) => Some(action),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
            }
        });
        Self { send, latest }
    }
}
struct Controller {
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
            w.set_window_title("FreeShow • Remote");
            let view = cx.new(|cx| Controller {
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
    fn toggle(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.state = None;
        self.status.clear();
        if self.connection.take().is_none() {
            match Endpoint::parse(&self.input.read(cx).value().to_string()) {
                Ok(endpoint) => {
                    w.focus(&self.focus);
                    let conn = Connection::new(endpoint);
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
            && conn.send.try_send(action).is_err()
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
                .child(div().flex_1().child(if live.is_some_and(|s| s.locked) {
                    "Output locked"
                } else {
                    "FreeShow • Remote"
                }))
                .child(live.map(|s| s.timer.clone()).unwrap_or_default());
        }
        top = top.child(
            btn(if connected { "Disconnect" } else { "Connect" })
                .on_click(cx.listener(|d, _, w, cx| d.toggle(w, cx))),
        );
        col().size_full().p_4().gap_3().bg(rgb(0x181820)).text_color(rgb(0xffffff)).track_focus(&self.focus)
            .on_key_down(cx.listener(|d,e:&KeyDownEvent,w,cx|{
                if !d.focus.is_focused(w){return;}
                match e.keystroke.key.as_str(){
                    "home"=>d.send(Action::First,cx),"end"=>d.send(Action::Last,cx),"b"=>d.send(Action::Text,cx),"right"|"space"=>d.send(Action::Next,cx),"left"=>d.send(Action::Previous,cx),"f1"=>d.send(Action::Clear,cx),_=>{}}
            }))
            .child(top)
            .when(!self.status.is_empty(),|x|x.child(self.status.clone()))
            .child(col().id("remote.text").overflow_y_scroll().flex_1().gap_4().justify_center()
                .child(div().text_size(px(25.)).line_height(px(32.)).child(live.and_then(|s|s.current.clone()).unwrap_or_else(||if connected{"".into()}else{"On the presenting computer, start the LAN remote in Functions and copy its address.".into()})))
                .when_some(live.and_then(|s|s.next.clone()), |d,s|d.child(div().text_color(rgb(0xbcbccd)).child(format!("Next   {s}")))))
            .when_some(live,|d,s|{
                let mut caption=s.group.clone().unwrap_or_default();
                if let Some(n)=s.slide {caption=format!("Slide {n}  •  {caption}");}
                if let Some(next)=s.next_group.as_ref().filter(|next|Some(*next)!=s.group.as_ref()) {
                    caption.push_str(&format!("   →   {next}"));
                }
                d.child(div().text_color(rgb(0xfa59ae)).truncate().child(caption))
            })
            .child(row().gap_2().justify_between().flex_wrap().children([("‹ Group",Action::PreviousGroup),(if live.is_some_and(|s|s.background_hidden){"Show media"}else{"Hide media"},Action::Background),("Group ›",Action::NextGroup)].map(|(name,a)|btn(name).opacity(if enabled{1.}else{0.4}).on_click(cx.listener(move|d,_,_,cx|d.send(a,cx))))))
            .child(row().gap_2().justify_between().children([("First",Action::First),(if live.is_some_and(|s|s.text_hidden){"Show text"}else{"Hide text"},Action::Text),("Last",Action::Last)].map(|(name,a)|btn(name).opacity(if enabled{1.}else{0.4}).on_click(cx.listener(move|d,_,_,cx|d.send(a,cx))))))
            .child(row().gap_2().justify_between().children([("Previous",Action::Previous),("Clear",Action::Clear),("Next",Action::Next)].map(|(name,a)|btn(name).opacity(if enabled{1.}else{0.4}).on_click(cx.listener(move|d,_,_,cx|d.send(a,cx))))))
    }
}
#[cfg(test)]
mod tests {
    use super::{Action, Endpoint};
    use crate::{remote::Remote, screen::Screen, show::Project};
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
