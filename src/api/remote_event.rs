//! FreeShow Remote's Socket.IO REMOTE event. Share the local API's validation,
//! deadline, bounded queue and filtered document projections. The browser
//! bundle and Engine.IO polling are intentionally absent.
use super::{AUTH_FIELDS, Call, MAX_OUTPUT, Shared, exchange, matches, send};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value as V, json};
use std::{
    net::TcpStream,
    sync::mpsc::SyncSender,
    time::{Duration, Instant},
};
use tungstenite::WebSocket;

pub(super) struct Remote {
    sid: String,
    active: bool,
    next: Instant,
    output: Option<V>,
}
struct Client<'a> {
    sid: &'a str,
    ws: &'a mut WebSocket<TcpStream>,
    shared: &'a Shared,
    tx: &'a SyncSender<Call>,
}
impl Client<'_> {
    fn emit(&mut self, channel: &str, data: V) -> Result<()> {
        let text = format!(
            "42{}",
            json!(["REMOTE",{"id":self.sid,"channel":channel,"data":data}])
        );
        ensure!(text.len() <= MAX_OUTPUT, "Remote response too large");
        send(self.ws, text)
    }
    fn ask(&self, query: V) -> Result<V> {
        let mut answer =
            exchange(self.shared, self.tx, query)?.context("Missing query response")?;
        ensure!(answer.get("data").is_some(), "Query unavailable");
        Ok(answer["data"].take())
    }
    fn show(&self, id: &str) -> Result<V> {
        let mut show = self.ask(json!({"action":"get_show","id":id}))?;
        ensure!(show.is_object(), "Show unavailable");
        show["id"] = json!(id);
        Ok(show)
    }
    fn initialize(&mut self) -> Result<()> {
        self.emit("ACCESS", V::Null)?;
        let shows = self.ask(json!({"action":"get_shows"}))?;
        self.emit("SHOWS", shows)?;
        let projects = self.ask(json!({"action":"get_projects"}))?;
        if let Some((id, p)) = projects.as_object().and_then(|m| m.iter().next()) {
            let mut project = p.clone();
            ensure!(project.is_object(), "Invalid project");
            project["id"] = json!(id);
            self.emit("PROJECTS", json!([project]))?;
            self.emit("PROJECT", json!(id))?;
        }
        Ok(())
    }
    fn update(&mut self, prior: &mut Option<V>, force: bool) -> Result<()> {
        let out = self.ask(json!({"action":"get_output"}))?;
        if !force && prior.as_ref() == Some(&out) {
            return Ok(());
        }
        let slide = &out["slide"];
        let mut view =
            json!({"slide":slide["index"],"layout":slide["layout"],"locked":out["locked"]});
        if let Some(id) = slide["id"].as_str() {
            let show = self.show(id)?;
            // A layout may have changed between the two reads. Never
            // announce an old index against a newly selected layout.
            if show["settings"]["activeLayout"] != slide["layout"] {
                return Ok(());
            }
            view["show"] = show;
        }
        self.emit("OUT_DATA", out.clone())?;
        self.emit("OUT", view)?;
        *prior = Some(out);
        Ok(())
    }
}

fn one_based(value: &V) -> Result<u64> {
    value
        .as_u64()
        .and_then(|n| n.checked_add(1))
        .context("Invalid slide index")
}
fn command(channel: &str, data: &V, output: Option<&V>) -> Result<V> {
    if channel == "OUT" {
        if data == "clear" {
            return Ok(json!({"action":"clear_all"}));
        }
        let (id, layout, n) = if data.is_object() {
            ensure!(
                data.as_object()
                    .unwrap()
                    .keys()
                    .all(|s| matches!(s.as_str(), "id" | "index" | "layout")),
                "Unexpected output field"
            );
            (&data["id"], &data["layout"], &data["index"])
        } else {
            let slide = &output.context("No output")?["slide"];
            (&slide["id"], &slide["layout"], data)
        };
        let mut request = json!({"action":"index_select_slide","showId":id.as_str().context("No show")?,"index":one_based(n)?});
        if !layout.is_null() {
            request["layoutId"] = layout.clone();
        }
        return Ok(request);
    }
    let name = channel
        .strip_prefix("API:")
        .context("Unknown remote channel")?;
    ensure!(
        !name.is_empty()
            && name.len() <= 64
            && name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c == b'_' || c.is_ascii_digit()),
        "Invalid action name"
    );
    let mut request = if data.is_null() {
        json!({})
    } else {
        data.clone()
    };
    ensure!(
        request.is_object()
            && request.get("action").is_none()
            && request.get("isVariable").is_none(),
        "Invalid command data"
    );
    ensure!(
        AUTH_FIELDS
            .iter()
            .filter(|k| **k != "key")
            .all(|k| request.get(*k).is_none()),
        "Unexpected credentials"
    );
    request["action"] = json!(name);
    if name == "index_select_slide" {
        request["index"] = json!(one_based(&request["index"])?);
    }
    Ok(request)
}

impl Remote {
    pub fn new() -> Self {
        Self {
            sid: crate::id(),
            active: false,
            next: Instant::now(),
            output: None,
        }
    }
    pub fn sid(&self) -> &str {
        &self.sid
    }
    pub fn active(&self) -> bool {
        self.active
    }
    pub fn poll(
        &mut self,
        ws: &mut WebSocket<TcpStream>,
        shared: &Shared,
        tx: &SyncSender<Call>,
    ) -> Result<()> {
        if self.active && Instant::now() >= self.next {
            let mut client = Client {
                sid: &self.sid,
                ws,
                shared,
                tx,
            };
            client.update(&mut self.output, false)?;
            self.next = Instant::now() + Duration::from_millis(450);
        }
        Ok(())
    }
    pub fn handle(
        &mut self,
        packet: V,
        ws: &mut WebSocket<TcpStream>,
        shared: &Shared,
        tx: &SyncSender<Call>,
        digest: &[u8; 32],
    ) -> Result<()> {
        ensure!(
            packet["id"].as_str() == Some(self.sid.as_str()),
            "Session mismatch"
        );
        let mut client = Client {
            sid: &self.sid,
            ws,
            shared,
            tx,
        };
        let channel = packet["channel"].as_str().context("Missing channel")?;
        let data = &packet["data"];
        if !self.active {
            if channel == "PASSWORD" {
                return client.emit("PASSWORD", json!({"password":true}));
            }
            if channel != "ACCESS" || !data.as_str().is_some_and(|s| matches(s, digest)) {
                client.emit("ERROR", json!({"key":"wrongPass"}))?;
                anyhow::bail!("Remote authentication required")
            }
            self.active = true;
            client.initialize()?;
            client.update(&mut self.output, true)?;
            self.next = Instant::now() + Duration::from_millis(450);
            return Ok(());
        }
        match channel {
            "SHOW" => {
                let show = client.show(data.as_str().context("Missing show ID")?)?;
                client.emit(channel, show)
            }
            "OUT" if data.is_null() => client.update(&mut self.output, true),
            _ => {
                let Ok(query) = command(channel, data, self.output.as_ref()) else {
                    return client.emit("ERROR", json!({"key":"invalidRequest"}));
                };
                match exchange(shared, tx, query)? {
                    Some(mut reply) if reply.get("data").is_some() => {
                        client.emit(channel, reply["data"].take())
                    }
                    Some(_) => client.emit("ERROR", json!({"key":"invalidRequest"})),
                    None => {
                        self.next = Instant::now();
                        Ok(())
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Server;
    use super::{V, command, json};
    use std::{net::TcpStream, time::Duration};
    use tungstenite::{Message, WebSocket};
    const SECRET: &str = "synthetic-only-local-test";
    const WAIT: Duration = Duration::from_secs(2);
    fn read(ws: &mut WebSocket<TcpStream>, code: &str) -> V {
        let frame = ws.read().unwrap().into_text().unwrap();
        serde_json::from_str(frame.strip_prefix(code).unwrap()).unwrap()
    }
    fn connect() -> (Server, WebSocket<TcpStream>, String) {
        let server = Server::start(0, SECRET).unwrap();
        let stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let (mut ws, _) = tungstenite::client(
            format!(
                "ws://127.0.0.1:{}/socket.io/?transport=websocket&EIO=4",
                server.port
            ),
            stream,
        )
        .unwrap();
        assert!(read(&mut ws, "0")["sid"].is_string());
        ws.send(Message::text("40")).unwrap();
        let id = read(&mut ws, "40")["sid"].as_str().unwrap().to_owned();
        (server, ws, id)
    }
    fn event(ws: &mut WebSocket<TcpStream>, id: &str, channel: &str, data: V) {
        ws.send(Message::text(format!(
            "42{}",
            json!(["REMOTE",{"id":id,"channel":channel,"data":data}])
        )))
        .unwrap();
    }
    fn expect(ws: &mut WebSocket<TcpStream>, id: &str, channel: &str) -> V {
        let mut msg = read(ws, "42");
        assert_eq!(msg[0], "REMOTE");
        assert_eq!(msg[1]["id"], id);
        assert_eq!(msg[1]["channel"], channel);
        msg[1]["data"].take()
    }
    fn answer(server: &Server, action: &str, data: V) {
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(call.data["action"], action);
        call.reply
            .send(Some(json!({"action":action,"data":data})))
            .unwrap();
    }
    #[test]
    fn wrong_password_and_preauth_control_never_reach_desk() {
        for (channel, data) in [("ACCESS", json!("wrong")), ("API:next_slide", V::Null)] {
            let (server, mut ws, id) = connect();
            event(&mut ws, &id, "PASSWORD", V::Null);
            assert_eq!(expect(&mut ws, &id, "PASSWORD"), json!({"password":true}));
            event(&mut ws, &id, channel, data);
            assert_eq!(expect(&mut ws, &id, "ERROR")["key"], "wrongPass");
            assert!(server.rx.try_recv().is_err());
        }
    }
    #[test]
    fn remote_loopback_initial_project_first_slide_and_changed_output() {
        let (server, mut ws, id) = connect();
        event(&mut ws, &id, "ACCESS", json!(SECRET));
        assert!(expect(&mut ws, &id, "ACCESS").is_null());
        answer(&server, "get_shows", json!({"s":{"name":"Service"}}));
        assert_eq!(expect(&mut ws, &id, "SHOWS")["s"]["name"], "Service");
        answer(&server, "get_projects", json!({"p":{"shows":[{"id":"s"}]}}));
        assert_eq!(expect(&mut ws, &id, "PROJECTS")[0]["id"], "p");
        assert_eq!(expect(&mut ws, &id, "PROJECT"), "p");
        answer(&server, "get_output", json!({"slide":null,"locked":false}));
        assert_eq!(expect(&mut ws, &id, "OUT_DATA")["locked"], false);
        assert!(expect(&mut ws, &id, "OUT")["slide"].is_null());
        event(
            &mut ws,
            &id,
            "API:index_select_slide",
            json!({"index":0,"showId":"s","layoutId":"a"}),
        );
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(
            call.data,
            json!({"action":"index_select_slide","index":1,"showId":"s","layoutId":"a"})
        );
        call.reply.send(None).unwrap();
        answer(
            &server,
            "get_output",
            json!({"slide":{"id":"s","index":0,"layout":"a"},"locked":false}),
        );
        answer(
            &server,
            "get_show",
            json!({"settings":{"activeLayout":"a"}}),
        );
        assert_eq!(expect(&mut ws, &id, "OUT_DATA")["slide"]["index"], 0);
        let view = expect(&mut ws, &id, "OUT");
        assert_eq!(view["slide"], 0);
        assert_eq!(view["show"]["id"], "s");
    }
    #[test]
    fn slide_offsets_and_envelope_validation() {
        let out = json!({"slide":{"id":"s","layout":"a"}});
        for i in [0, 1, 2, 3] {
            let expected =
                json!({"action":"index_select_slide","showId":"s","layoutId":"a","index":i+1});
            assert_eq!(command("OUT", &json!(i), Some(&out)).unwrap(), expected);
            assert_eq!(
                command("OUT", &json!({"id":"s","layout":"a","index":i}), None).unwrap(),
                expected
            );
        }
        for n in [json!(-1), json!(u64::MAX), json!("2"), json!(1.2)] {
            assert!(command("API:index_select_slide", &json!({"index":n}), None).is_err());
        }
        for data in [
            json!({"action":"clear_all"}),
            json!({"password":"x"}),
            json!({"isVariable":true}),
        ] {
            assert!(command("API:next_slide", &data, None).is_err());
        }
        assert!(command("OUT", &json!(0), None).is_err());
        assert_eq!(
            command("OUT", &json!("clear"), None).unwrap()["action"],
            "clear_all"
        );
    }
}
