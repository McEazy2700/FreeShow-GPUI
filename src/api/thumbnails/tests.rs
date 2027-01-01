use super::*;
use crate::api::{
    tests::{PASSWORD, WAIT, http, response},
    wire::Server,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{Rgba, RgbaImage};
use std::{fs, path::Path, sync::mpsc};

fn budget() -> prepare::Budget {
    prepare::Budget {
        stop: Arc::new(AtomicBool::new(false)),
        deadline: Instant::now() + REVIEW_TIME,
    }
}
fn picture(dir: &Path) -> PathBuf {
    let path = dir.join("sample.png");
    let mut img = RgbaImage::from_pixel(64, 32, Rgba([230, 67, 11, 255]));
    img.put_pixel(0, 0, Rgba([91, 57, 39, 0]));
    img.save(&path).unwrap();
    path
}
fn document(path: &Path, n: usize) {
    let children = (0..n)
        .map(|i| format!("{} 0 R", 3 + i * 2))
        .collect::<Vec<_>>()
        .join(" ");
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Count {n} /Kids [{children}] >>"),
    ];
    for i in 0..n {
        let (w, h, color) = if i == 0 {
            (200, 100, "1 0 0")
        } else {
            (100, 200, "0 0 1")
        };
        let body = format!("{color} rg 0 0 {w} {h} re f");
        let stream = objects.len() + 2;
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << >> /Contents {stream} 0 R >>"));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{body}\nendstream",
            body.len()
        ));
    }
    let mut out = "%PDF-1.6\n".to_owned();
    let mut refs = "0000000000 65535 f \n".to_owned();
    for (i, object) in objects.iter().enumerate() {
        refs.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let at = out.len();
    let size = objects.len() + 1;
    out.push_str(&format!(
        "xref\n0 {size}\n{refs}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n"
    ));
    fs::write(path, out).unwrap();
}
fn decode(url: &V) -> RgbaImage {
    let raw = url.as_str().unwrap();
    let data = STANDARD
        .decode(raw.split_once(";base64,").unwrap().1)
        .unwrap();
    image::load_from_memory(&data).unwrap().into_rgba8()
}
fn approved(path: &Path) -> State {
    let mut state = State::default();
    let snapshot = prepare::load(path.to_owned(), budget()).unwrap().snapshot;
    state.check_capacity(&snapshot).unwrap();
    state.enabled.push(Arc::new(snapshot));
    state
}
fn answer(state: &mut State, data: V) -> Result<V> {
    state.request(&data)?.render(Instant::now() + WAIT)
}

#[test]
fn only_approved_snapshot_pixels_ever_reach_a_controller() {
    let dir = tempfile::tempdir().unwrap();
    let path = picture(dir.path());
    let get = json!({"action":"get_thumbnail","path":path});
    assert!(State::default().request(&get).is_err());
    let mut state = approved(&path);
    let key = state.items()[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(state.items()[0]["name"], "sample.png");
    let parent = dir.path().file_name().unwrap().to_str().unwrap();
    assert!(!state.items().to_string().contains(parent));
    fs::write(&path, b"new contents must not be accessed").unwrap();
    let result = answer(&mut state, get.clone()).unwrap();
    assert_eq!(result["path"], key);
    assert!(!result.to_string().contains(parent));
    let pic = decode(&result["data"]);
    assert_eq!(pic.dimensions(), (64, 32));
    assert_eq!(pic.get_pixel(0, 0).0, [0; 4]);
    assert_eq!(pic.get_pixel(8, 8).0, [230, 67, 11, 255]);
    fs::remove_file(&path).unwrap();
    assert_eq!(
        answer(&mut state, json!({"action":"get_thumbnail","id":key})).unwrap(),
        result
    );
    let active = state.request(&get).unwrap().source;
    assert!(state.approved(&active));
    state.revoke(&key);
    assert!(!state.approved(&active));
    assert!(state.request(&get).is_err());
}

#[test]
fn pdf_order_color_sizes_and_continuation_use_approved_jpegs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Lecture.pdf");
    document(&path, 2);
    let mut state = approved(&path);
    let key = state.items()[0]["id"].clone();
    let action = "get_pdf_thumbnails";
    let get = json!({"action":action,"path":key});
    fs::remove_file(&path).unwrap();
    let result = answer(&mut state, get).unwrap();
    let data = &result["data"];
    assert_eq!(data["path"], key);
    assert_eq!(data["pageCount"], 2);
    assert_eq!(data["pages"].as_array().unwrap().len(), 2);
    assert!(data["nextOffset"].is_null());
    let red = decode(&data["pages"][0]);
    assert_eq!(red.dimensions(), (480, 240));
    assert!(red.get_pixel(100, 80)[0] > 245);
    let blue = decode(&data["pages"][1]);
    assert_eq!(blue.dimensions(), (240, 480));
    assert!(blue.get_pixel(80, 100)[2] > 245);
    let first = answer(
        &mut state,
        json!({"action":action,"id":key,"data":{"width":160,"limit":1}}),
    )
    .unwrap();
    assert_eq!(decode(&first["data"]["pages"][0]).dimensions(), (160, 80));
    assert_eq!(first["data"]["nextOffset"], 1);
    let last = answer(
        &mut state,
        json!({"action":action,"id":key,"data":{"offset":1}}),
    )
    .unwrap();
    assert_eq!(last["data"]["pages"][0], data["pages"][1]);
    assert!(last["data"]["nextOffset"].is_null());
}

#[test]
fn invalid_and_oversize_local_inputs_and_remote_path_probes_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let img = picture(dir.path());
    for path in [
        "//invalid/share/poster.png",
        "../alternate.jpg",
        "https://example.invalid/image.png",
        "file:///tmp/foo.png",
    ] {
        assert!(prepare::load(path.into(), budget()).is_err());
    }
    #[cfg(unix)]
    {
        let link = dir.path().join("copy.png");
        std::os::unix::fs::symlink(&img, &link).unwrap();
        assert!(prepare::load(link, budget()).is_err());
    }
    let too_many = dir.path().join("many.pdf");
    document(&too_many, MAX_PAGES + 1);
    assert!(prepare::load(too_many, budget()).is_err());
    let corrupt = dir.path().join("corrupt.mp4");
    fs::write(&corrupt, b"invalid video header").unwrap();
    assert!(prepare::load(corrupt, budget()).is_err());
    let cancelled = budget();
    cancelled.stop.store(true, Ordering::Release);
    assert!(prepare::load(img.clone(), cancelled).is_err());
    let mut state = approved(&img);
    let key = state.items()[0]["id"].clone();
    let action = "get_thumbnail";
    for bad in [
        json!({"action":action}),
        json!({"action":"get_pdf_thumbnails","path":key}),
        json!({"action":action,"id":img}),
        json!({"action":action,"id":key,"path":img}),
        json!({"action":action,"id":key,"data":null}),
        json!({"action":action,"id":key,"data":{"width":0}}),
        json!({"action":action,"id":key,"data":{"height":481}}),
        json!({"action":action,"id":key,"data":{"offset":1}}),
        json!({"action":action,"id":key,"data":{"width":"10"}}),
        json!({"action":action,"id":key,"pathOverride":img}),
        json!({"action":action,"path":"https://example.invalid/other.png"}),
        json!({"action":action,"path":"//private/dir/file.pdf"}),
    ] {
        assert!(state.request(&bad).is_err(), "{bad}");
    }
    assert!(
        state
            .request(&json!({"action":action,"id":key}))
            .unwrap()
            .render(Instant::now())
            .is_err()
    );
}

#[test]
fn oversized_replies_split_only_at_page_boundaries() {
    let mut state = State::default();
    let item = Snapshot {
        key: "doc".into(),
        path: "unused".into(),
        name: "Large".into(),
        kind: Kind::Pdf,
        pages: (0..4)
            .map(|_| Page {
                bytes: vec![33; MAX_PAGE],
                width: 480,
                height: 480,
            })
            .collect(),
    };
    state.enabled.push(Arc::new(item));
    let body = answer(
        &mut state,
        json!({"action":"get_pdf_thumbnails","id":"doc"}),
    )
    .unwrap();
    assert_eq!(body["data"]["nextOffset"], 1);
    assert!(serde_json::to_vec(&body).unwrap().len() < 512 * 1024);
    assert_eq!(body["data"]["pages"].as_array().unwrap().len(), 1);
    let source = state.enabled[0].clone();
    assert!(state.check_capacity(&source).is_err());
    state.enabled.resize(MAX_ITEMS, source.clone());
    assert!(state.check_capacity(&source).is_err());
}

#[test]
fn thumbnail_transport_refuses_path_queries_in_urls_and_requires_authorization() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let auth = format!("Authorization: Bearer {PASSWORD}\r\n");
    for action in ["get_thumbnail", "get_pdf_thumbnails"] {
        response(
            http(port, "GET", &format!("/?action={action}"), &auth, ""),
            405,
        );
        let body = json!({"action":action,"id":"approved"}).to_string();
        let h = format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        response(http(port, "POST", "/", &h, &body), 401);
        assert!(server.rx.try_recv().is_err());
        let pending = http(port, "POST", "/", &format!("{auth}{h}"), &body);
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert!(handles(&call.data));
        call.reply.send(Some(error())).unwrap();
        assert_eq!(response(pending, 400), error());
    }
}

pub(super) struct Probe {
    page: &'static str,
    drawer: &'static str,
    reply: Option<mpsc::Receiver<Option<V>>>,
}
impl Desk {
    pub(crate) fn thumbnails_ready(&self) -> bool {
        self.api.thumbnails.pending.is_none() && !self.api.thumbnails.busy
    }
    fn thumbnail_probe(&mut self, data: V, w: &mut Window, cx: &mut Context<Self>) {
        let (reply, rx) = mpsc::sync_channel(1);
        self.api.thumbnails.probe.as_mut().unwrap().reply = Some(rx);
        self.queue_thumbnail_request(
            Call {
                data,
                reply,
                deadline: Instant::now() + WAIT,
                chat_waiter: None,
            },
            w,
            cx,
        );
    }
    fn thumbnail_reply(&mut self) -> V {
        self.api
            .thumbnails
            .probe
            .as_mut()
            .unwrap()
            .reply
            .take()
            .unwrap()
            .try_recv()
            .unwrap()
            .unwrap()
    }
    fn review_key(&self) -> String {
        let t = &self.api.thumbnails;
        t.review
            .as_ref()
            .unwrap_or_else(|| panic!("Missing local preview • {}", t.notice))
            .snapshot
            .key
            .clone()
    }
    pub(crate) fn exercise_thumbnails(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::panel::Button;
        assert!(crate::operator::DATA.get().is_some());
        match step {
            0 => {
                assert!(self.api.server.is_none() && !self.locked);
                self.api.server = Some(Server::start(0, PASSWORD).unwrap());
                self.api.thumbnails.probe = Some(Probe {
                    page: self.page,
                    drawer: self.drawer,
                    reply: None,
                });
                self.page = "API";
                self.drawer = "";
                self.prepare_thumbnail(picture(&crate::home()), w, cx);
                cx.notify();
            }
            1 => {
                let key = self.review_key();
                let get = json!({"action":"get_thumbnail","id":key});
                self.thumbnail_probe(get.clone(), w, cx);
                assert_eq!(self.thumbnail_reply()["status"], 400);
                self.thumbnail_op(Button::Share(key), w, cx).unwrap();
                self.thumbnail_probe(get, w, cx);
                cx.notify();
            }
            2 => {
                let reply = self.thumbnail_reply();
                assert_eq!(decode(&reply["data"]).get_pixel(8, 8).0, [230, 67, 11, 255]);
                let key = reply["id"].as_str().unwrap().to_owned();
                self.thumbnail_probe(json!({"action":"get_thumbnail","id":key}), w, cx);
                assert!(self.api.thumbnails.busy);
                self.thumbnail_op(Button::Revoke(key), w, cx).unwrap();
                let path = crate::home().join("Example.pdf");
                document(&path, 2);
                self.prepare_thumbnail(path, w, cx);
                cx.notify();
            }
            3 => {
                assert_eq!(self.thumbnail_reply()["status"], 400);
                self.thumbnail_op(Button::Next, w, cx).unwrap();
                assert_eq!(self.api.thumbnails.review.as_ref().unwrap().current, 1);
                cx.notify();
            }
            4 => {
                let key = self.review_key();
                self.thumbnail_op(Button::Share(key.clone()), w, cx)
                    .unwrap();
                self.thumbnail_probe(json!({"action":"get_pdf_thumbnails","path":key}), w, cx);
                cx.notify();
            }
            5 => {
                let pages = self.thumbnail_reply()["data"]["pages"].take();
                assert_eq!(pages.as_array().unwrap().len(), 2);
                assert!(decode(&pages[1]).get_pixel(50, 50)[2] > 245);
                let clip =
                    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/motion.mp4");
                self.prepare_thumbnail(clip, w, cx);
                cx.notify();
            }
            6 => {
                let key = self.review_key();
                self.thumbnail_op(Button::Share(key.clone()), w, cx)
                    .unwrap();
                self.thumbnail_probe(json!({"action":"get_thumbnail","id":key}), w, cx);
                cx.notify();
            }
            7 => {
                let image = decode(&self.thumbnail_reply()["data"]);
                assert_eq!(image.dimensions(), (160, 90));
                for (x, y, rgb) in [
                    (11, 77, [255u8, 0, 0]),
                    (101, 53, [0, 0, 255]),
                    (113, 5, [255, 0, 255]),
                    (149, 17, [0, 255, 255]),
                ] {
                    let actual = image.get_pixel(x, y);
                    assert!(
                        (0..3).all(|i| actual[i].abs_diff(rgb[i]) <= 65),
                        "Unexpected poster pixel at ({x},{y}) • {actual:?}"
                    );
                }
                self.thumbnail_probe(json!({"action":"get_thumbnail_items"}), w, cx);
                let listed = self.thumbnail_reply();
                assert_eq!(listed["data"].as_array().unwrap().len(), 2);
                let prior = self.api.thumbnails.probe.take().unwrap();
                self.api.stop(w, cx);
                assert!(self.api.thumbnails.enabled.is_empty());
                self.page = prior.page;
                self.drawer = prior.drawer;
                self.sync(cx);
            }
            _ => unreachable!(),
        }
    }
}
