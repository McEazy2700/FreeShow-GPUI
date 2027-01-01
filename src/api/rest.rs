//! FreeShow's JSON REST interface. Single-request HTTP/1.1, never serving
//! HTML or files. The operator explicitly enables this transport alongside
//! WebSockets. Both listeners use the same authorization and command queue.
use super::{Call, MAX_INPUT, MAX_OUTPUT, Shared, auth, exchange, matches};
use serde_json::{Value as V, json};
use std::{
    io::{self, Read, Write},
    net::TcpStream,
    sync::{atomic::Ordering, mpsc::SyncSender},
    time::{Duration, Instant},
};
use tungstenite::http::StatusCode as Code;

type Checked<T> = Result<T, Code>;
const HEADER: usize = 8192;
const DEADLINE: Duration = Duration::from_secs(3);

// On the shared port, leave the WebSocket handshake and any following frames
// untouched. This also handles clients sending a fragmented HTTP request line.
pub(super) fn websocket(socket: &TcpStream) -> io::Result<bool> {
    let mut bytes = [0u8; HEADER];
    let start = Instant::now();
    socket.set_read_timeout(Some(DEADLINE))?;
    loop {
        let n = socket.peek(&mut bytes)?;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&bytes[..n]) {
            Ok(httparse::Status::Complete(_)) => {
                return Ok(request.headers.iter().any(|h| {
                    h.name.eq_ignore_ascii_case("upgrade")
                        && h.value.eq_ignore_ascii_case(b"websocket")
                }));
            }
            Ok(httparse::Status::Partial) if n > 0 && n < HEADER && start.elapsed() < DEADLINE => {
                std::thread::sleep(Duration::from_millis(4));
            }
            _ => return Ok(false),
        }
    }
}
fn unique<'a>(headers: &[httparse::Header<'a>], key: &str) -> Checked<Option<&'a str>> {
    let mut matches = headers.iter().filter(|h| h.name.eq_ignore_ascii_case(key));
    let Some(v) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Err(Code::BAD_REQUEST);
    }
    Ok(Some(
        std::str::from_utf8(v.value)
            .map_err(|_| Code::BAD_REQUEST)?
            .trim(),
    ))
}

fn parse_query(query: &str) -> Checked<V> {
    let mut action = None;
    let mut args = None;
    for (k, v) in form_urlencoded::parse(query.as_bytes()) {
        match k.as_ref() {
            "action" if action.is_none() => action = Some(v),
            "data" if args.is_none() => args = Some(v),
            // Keep session credentials out of URLs and browser history.
            _ => return Err(Code::BAD_REQUEST),
        }
    }
    let Some(action) = action else {
        return Err(Code::BAD_REQUEST);
    };
    if matches!(
        action.as_ref(),
        "change_variable"
            | "close"
            | "send_rest_command"
            | "emit_action"
            | "edit_timer"
            | "mark_active_as_played"
            | "toggle_log_song_usage"
            | "unmark_all_as_played"
            | "start_scripture"
            | "scripture_next"
            | "scripture_previous"
            | "id_select_project"
            | "index_select_project"
            | "name_select_project"
            | "create_project"
            | "rename_project"
            | "add_to_project"
            | "delete_project"
            | "restore_project"
            | "get_thumbnail"
            | "get_slide_thumbnail"
            | "get_pdf_thumbnails"
            | "delete_show"
            | "restore_show"
            | "remove_project_item"
            | "set_next_slide_timer"
            | "change_layout"
            | "disable_slide"
            | "add_group"
            | "rearrange_groups"
            | "transpose_show_up"
            | "transpose_show_down"
            | "set_plain_text"
            | "set_show"
            | "create_show"
            | "play_audio"
            | "play_media"
            | "start_audio_effect"
            | "start_playlist"
            | "show_live_source"
            | "smart_toggle_stt"
            | "start_audio_stream"
            | "start_camera"
            | "start_screen"
            | "spotify_play"
            | "spotify_pause"
            | "spotify_previous"
            | "spotify_next"
            | "spotify_fade_out"
            | "start_webrtc_stream"
            | "stop_webrtc_stream"
            | "start_rtmp_stream"
            | "stop_rtmp_stream"
            | "toggle_icecast"
            | "send_midi"
            | "start_output_recording"
            | "stop_output_recording"
            | "start_microphone"
            | "stop_microphone"
            | "toggle_audio_recording"
            | "obs_set_scene"
            | "obs_start_livestream"
            | "obs_stop_livestream"
            | "obs_start_recording"
            | "obs_stop_recording"
            | "name_start_playlist"
            | "set_template"
            | "change_transition"
            | "change_slide_timeline_speed"
            | "start_slide_timers"
            | "start_metronome"
            | "id_start_effect"
            | "interaction_start"
            | "interaction_stop"
            | "interaction_next"
            | "interaction_previous"
            | "change_output_style"
            | "id_select_output_style"
            | "name_run_action"
            | "run_action"
            | "toggle_action"
            | "sync_content_provider"
            | "id_select_stage_layout"
            | "change_stage_output_layout"
    ) {
        return Err(Code::METHOD_NOT_ALLOWED);
    }
    let mut data: V =
        serde_json::from_str(args.as_deref().unwrap_or("{}")).map_err(|_| Code::BAD_REQUEST)?;
    if !data.is_object() || data.get("action").is_some() {
        return Err(Code::BAD_REQUEST);
    }
    data["action"] = V::String(action.into_owned());
    Ok(data)
}

fn more(stream: &mut TcpStream, dst: &mut [u8], start: Instant) -> Checked<usize> {
    let Some(timeout) = DEADLINE
        .checked_sub(start.elapsed())
        .filter(|n| !n.is_zero())
    else {
        return Err(Code::REQUEST_TIMEOUT);
    };
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|_| Code::REQUEST_TIMEOUT)?;
    match stream.read(dst) {
        Ok(0) => Err(Code::BAD_REQUEST),
        Ok(n) => Ok(n),
        Err(_) => Err(Code::REQUEST_TIMEOUT),
    }
}

fn receive(stream: &mut TcpStream, secret: &[u8; 32]) -> Checked<V> {
    let start = Instant::now();
    let mut input = [0u8; HEADER];
    let mut n = 0usize;
    loop {
        if n == HEADER {
            return Err(Code::REQUEST_HEADER_FIELDS_TOO_LARGE);
        }
        n += more(stream, &mut input[n..], start)?;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut req = httparse::Request::new(&mut headers);
        let httparse::Status::Complete(offset) =
            req.parse(&input[..n]).map_err(|_| Code::BAD_REQUEST)?
        else {
            continue;
        };
        let h = req.headers;
        if req.version != Some(1) {
            return Err(Code::HTTP_VERSION_NOT_SUPPORTED);
        }
        let address = stream
            .local_addr()
            .map_err(|_| Code::INTERNAL_SERVER_ERROR)?;
        let host = unique(h, "host")?.ok_or(Code::BAD_REQUEST)?;
        if !(host == address.to_string() || host == format!("localhost:{}", address.port()))
            || h.iter().any(|v| {
                v.name.eq_ignore_ascii_case("origin")
                    || v.name.to_ascii_lowercase().starts_with("sec-fetch-")
            })
        {
            return Err(Code::FORBIDDEN);
        }
        if unique(h, "transfer-encoding")?.is_some()
            || unique(h, "content-encoding")?.is_some()
            || unique(h, "upgrade")?.is_some()
        {
            return Err(Code::BAD_REQUEST);
        }
        if unique(h, "expect")?.is_some() {
            return Err(Code::EXPECTATION_FAILED);
        }
        let token = unique(h, "authorization")?;
        let key = unique(h, "x-api-key")?;
        if token.is_some() && key.is_some() {
            return Err(Code::BAD_REQUEST);
        }
        let credential = token.or(key);
        if credential.is_some_and(|s| !matches(s, secret)) {
            return Err(Code::UNAUTHORIZED);
        }
        let target = req.path.ok_or(Code::BAD_REQUEST)?;
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if path != "/" {
            return Err(Code::NOT_FOUND);
        }
        let length = unique(h, "content-length")?.unwrap_or("0");
        if !length.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Code::BAD_REQUEST);
        }
        let length: usize = length.parse().map_err(|_| Code::BAD_REQUEST)?;
        if length > MAX_INPUT {
            return Err(Code::PAYLOAD_TOO_LARGE);
        }
        let prefix = &input[offset..n];
        if prefix.len() > length {
            return Err(Code::BAD_REQUEST);
        }
        let data = match req.method {
            Some("GET") => {
                if credential.is_none() {
                    return Err(Code::UNAUTHORIZED);
                }
                if length != 0 {
                    return Err(Code::BAD_REQUEST);
                }
                parse_query(query)?
            }
            Some("POST") => {
                if !query.is_empty() {
                    return Err(Code::BAD_REQUEST);
                }
                let kind = unique(h, "content-type")?
                    .unwrap_or_default()
                    .split(';')
                    .next()
                    .unwrap_or_default()
                    .trim();
                if !kind.eq_ignore_ascii_case("application/json") {
                    return Err(Code::UNSUPPORTED_MEDIA_TYPE);
                }
                let mut body = vec![0u8; length];
                body[..prefix.len()].copy_from_slice(prefix);
                let mut n = prefix.len();
                while n < body.len() {
                    n += more(stream, &mut body[n..], start)?;
                }
                let data: V = serde_json::from_slice(&body).map_err(|_| Code::BAD_REQUEST)?;
                if credential.is_none() && !auth(&data, secret) {
                    return Err(Code::UNAUTHORIZED);
                }
                data
            }
            _ => return Err(Code::METHOD_NOT_ALLOWED),
        };
        if !data.is_object() {
            return Err(Code::BAD_REQUEST);
        }
        return Ok(data);
    }
}

fn write_response(stream: &mut TcpStream, code: Code, body: &[u8]) -> io::Result<()> {
    stream.set_write_timeout(Some(Duration::from_millis(600)))?;
    write!(
        stream,
        "HTTP/1.1 {code}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n"
    )?;
    if code != Code::NO_CONTENT {
        write!(
            stream,
            "Content-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\n",
            body.len()
        )?;
    }
    stream.write_all(b"\r\n")?;
    stream.write_all(body)
}
// A REST choice prompt may wait on its own worker, never on the operator
// thread. One slot maximum leaves the other connections free for controls.
struct Waiting<'a>(&'a std::sync::atomic::AtomicBool);
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
fn choice(shared: &Shared, tx: &SyncSender<Call>, data: V) -> Checked<Option<V>> {
    if shared.rest_chat_busy.swap(true, Ordering::AcqRel) {
        return Err(Code::TOO_MANY_REQUESTS);
    }
    let _waiting = Waiting(&shared.rest_chat_busy);
    let (answer, rx) = std::sync::mpsc::sync_channel(1);
    let until = Instant::now() + super::chat_bus::RESPONSE_TIME;
    let result = super::request(shared, tx, data, Some(super::Waiter { until, answer }))
        .map_err(|_| Code::SERVICE_UNAVAILABLE)?;
    let Some(ack) = result.as_ref().filter(|v| v["status"] == "received") else {
        return Ok(result);
    };
    let id = ack["id"].as_str().ok_or(Code::BAD_REQUEST)?;
    loop {
        if shared.stopped.load(Ordering::Acquire) {
            return Err(Code::SERVICE_UNAVAILABLE);
        }
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(Some(json!({"messageId":id,"status":"timeout"})));
        }
        match rx.recv_timeout(remaining.min(Duration::from_millis(100))) {
            Ok(answer) => return Ok(Some(answer)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Ok(Some(json!({"messageId":id,"status":"cancelled"})));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn response(
    stream: &mut TcpStream,
    shared: &Shared,
    tx: &SyncSender<Call>,
    secret: &[u8; 32],
) -> Checked<(Code, Vec<u8>)> {
    let data = receive(stream, secret)?;
    let answer = if data["action"] == "send_chat_message"
        && data["options"].as_array().is_some_and(|a| !a.is_empty())
    {
        choice(shared, tx, data)?
    } else {
        exchange(shared, tx, data).map_err(|_| Code::SERVICE_UNAVAILABLE)?
    };
    let Some(value) = answer else {
        return Ok((Code::NO_CONTENT, vec![]));
    };
    let code = match value["status"].as_u64() {
        Some(400) => Code::BAD_REQUEST,
        Some(423) => Code::LOCKED,
        _ => Code::OK,
    };
    let bytes = serde_json::to_vec(&value).map_err(|_| Code::INTERNAL_SERVER_ERROR)?;
    if bytes.len() > MAX_OUTPUT {
        return Err(Code::PAYLOAD_TOO_LARGE);
    }
    Ok((code, bytes))
}
pub(super) fn serve(
    mut stream: TcpStream,
    shared: &Shared,
    tx: &SyncSender<Call>,
    secret: &[u8; 32],
) {
    let _ = stream.set_nodelay(true);
    let (status, body) = response(&mut stream, shared, tx, secret).unwrap_or_else(|code| {
        let message = code.canonical_reason().unwrap_or("Request refused");
        (
            code,
            json!({"status":code.as_u16(),"error":message})
                .to_string()
                .into_bytes(),
        )
    });
    if !shared.stopped.load(Ordering::Acquire) {
        let _ = write_response(&mut stream, status, &body);
    }
}
