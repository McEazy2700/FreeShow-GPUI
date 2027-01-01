use super::*;
use crate::{
    Cmd, Show,
    api::{
        tests::{PASSWORD, WAIT, http, response},
        wire::Server,
    },
    catalog::drawer::Action,
    organization::{Action::Home, Nav},
};
use std::sync::{Arc, mpsc};

fn target() -> Target {
    Target {
        source: Source::Show,
        id: "song".into(),
        name: "Morning".into(),
        archive: true,
        revision: 3,
    }
}

#[test]
fn approval_is_scoped_to_session_selection_source_revision_and_direction() {
    let t = target();
    let mut grant = Grant::new(t.clone(), 1, 2);
    assert!(grant.current(&t, 1, 2));
    assert!(!grant.current(&t, 2, 2));
    assert!(!grant.current(&t, 1, 3));
    for different in [
        Target {
            id: "other".into(),
            ..target()
        },
        Target {
            name: "Updated".into(),
            ..target()
        },
        Target {
            archive: false,
            ..target()
        },
        Target {
            source: Source::Project,
            ..target()
        },
        Target {
            revision: 4,
            ..target()
        },
    ] {
        assert!(!grant.current(&different, 1, 2));
    }
    grant.expires = Instant::now();
    assert!(!grant.current(&t, 1, 2));
    for bad in ["", "../index", "x\n", "C:\\private", "https://host"] {
        assert!(
            !Target {
                id: bad.into(),
                ..target()
            }
            .valid()
        );
    }
}

#[test]
fn explicit_preview_exact_identity_and_no_unrelated_fields() {
    for source in [Source::Project, Source::Show] {
        for archive in [true, false] {
            let mut grant = Grant::new(
                Target {
                    source,
                    archive,
                    ..target()
                },
                1,
                2,
            );
            let action = source.action(archive);
            let preview = json!({"action":action,"preview":true});
            let post = json!({"action":action,"preview":false,"id":"song","expectedRevision":grant.revision});
            assert!(handles(&post));
            assert!(grant.parse(&preview).unwrap());
            assert!(grant.parse(&post).is_err());
            grant.reviewed = true;
            assert!(!grant.parse(&post).unwrap());
            for data in [
                json!({"action":action,"id":"song"}),
                json!({"action":action,"id":"other","preview":true}),
                json!({"action":action,"id":"song","preview":"true"}),
                json!({"action":action,"id":"song","preview":false}),
                json!({"action":action,"expectedRevision":grant.revision,"preview":false}),
                json!({"action":action,"expectedRevision":id(),"id":"song","preview":false}),
                json!({"action":source.action(!archive),"preview":true}),
                json!({"action":action,"preview":true,"path":"anything"}),
                json!({"action":action,"preview":true,"isVariable":true}),
            ] {
                assert!(grant.parse(&data).is_err(), "{data}");
            }
            assert!(grant.response(false)["data"].get("revision").is_none());
        }
    }
}

#[test]
fn archive_routes_require_authenticated_post() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let auth = format!("Authorization: Bearer {PASSWORD}\r\n");
    for action in [
        "delete_show",
        "restore_show",
        "delete_project",
        "restore_project",
    ] {
        response(
            http(port, "GET", &format!("/?action={action}"), &auth, ""),
            405,
        );
        let body = json!({"action":action,"preview":true}).to_string();
        let h = format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        response(http(port, "POST", "/", &h, &body), 401);
        assert!(server.rx.try_recv().is_err());
        let pending = http(port, "POST", "/", &format!("{auth}{h}"), &body);
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert!(handles(&call.data));
        call.reply.send(Some(refused(false))).unwrap();
        response(pending, 400);
    }
}

pub(super) struct Probe {
    active: Arc<Show>,
    revision: u64,
    undo: usize,
    page: &'static str,
    drawer: &'static str,
    catalog: crate::catalog::Catalog,
    pool: crate::catalog::drawer::Drawer,
    organization: crate::organization::State,
    rx: Option<mpsc::Receiver<Option<V>>>,
}
impl Desk {
    pub(crate) fn archive_ready(&self) -> bool {
        !self.api.archive.busy
            && self.pool_ready()
            && self.catalog_ready()
            && self.organization_ready()
    }
    fn archive_probe(&mut self, data: V, w: &mut Window, cx: &mut Context<Self>) {
        let (reply, rx) = mpsc::sync_channel(1);
        self.api.archive.probe.as_mut().unwrap().rx = Some(rx);
        self.queue_archive_request(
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
    fn archive_reply(&mut self) -> V {
        self.api
            .archive
            .probe
            .as_mut()
            .unwrap()
            .rx
            .take()
            .unwrap()
            .try_recv()
            .unwrap()
            .unwrap()
    }
    pub(crate) fn exercise_archive(&mut self, step: usize, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let preview = json!({"action":"delete_show","preview":true});
        let apply = |answer: V| {
            assert_eq!(answer["data"]["applied"], false, "{answer}");
            json!({"action":answer["action"],"id":answer["data"]["id"],"expectedRevision":answer["data"]["revision"],"preview":false})
        };
        match step {
            0 => {
                assert!(self.api.server.is_none() && !self.locked);
                self.api.server = Some(Server::start(0, PASSWORD).unwrap());
                self.api.archive.probe = Some(Box::new(Probe {
                    active: self.project().shows[self.selection.show].clone(),
                    revision: self.writer.revision(),
                    undo: self.undo.len(),
                    page: self.page,
                    drawer: self.drawer,
                    catalog: std::mem::take(&mut self.catalog),
                    pool: std::mem::take(&mut self.pool),
                    organization: std::mem::take(&mut self.organization),
                    rx: None,
                }));
                self.page = "Show";
                self.menu = "";
                self.popup = None;
                self.start_archive_shows(w, cx);
            }
            1 => {
                self.check_archive_shows(2, 0);
                let choice = self.select_archive_show(0, w, cx);
                self.archive_probe(preview.clone(), w, cx);
                assert_eq!(self.archive_reply()["status"], 400);
                self.handle(Cmd::Pool(Action::ArchiveAccess(choice)), w, cx);
                self.archive_probe(preview, w, cx);
            }
            2 => {
                let reply = self.archive_reply();
                assert_eq!(reply["data"]["name"], "River", "{reply} • {}", self.status);
                self.archive_probe(apply(reply), w, cx);
                assert!(self.api.archive.busy);
                self.select_archive_show(1, w, cx);
            }
            3 => {
                assert_eq!(self.archive_reply()["status"], 400);
                self.check_archive_shows(2, 0);
                let choice = self.select_archive_show(1, w, cx);
                self.handle(Cmd::Pool(Action::ArchiveAccess(choice)), w, cx);
                self.archive_probe(preview, w, cx);
            }
            4 => {
                let answer = self.archive_reply();
                assert_eq!(
                    answer["data"]["name"], "Welcome",
                    "{answer} • {}",
                    self.status
                );
                self.archive_probe(apply(answer), w, cx);
            }
            5 => {
                assert_eq!(
                    self.archive_reply()["data"]["applied"],
                    true,
                    "{}",
                    self.status
                );
                self.check_archive_shows(1, 1);
                self.archive_probe(preview, w, cx);
                assert_eq!(self.archive_reply()["status"], 400);
                self.handle(Cmd::Pool(Action::Archived), w, cx);
            }
            6 => {
                self.check_archive_shows(1, 1);
                let choice = self.select_archive_show(0, w, cx);
                assert!(self.pool_action(Action::Add(None), w, cx).is_err());
                self.handle(Cmd::Pool(Action::SetArchive(choice, false, false)), w, cx);
                self.check_archive_shows(1, 1);
                self.handle(Cmd::Pool(Action::SetArchive(choice, false, true)), w, cx);
            }
            7 => {
                self.check_archive_shows(0, 0);
                self.handle(Cmd::Pool(Action::Current), w, cx);
                self.drawer = "";
                self.start_archive_project(w, cx);
            }
            8 => {
                self.check_archive_project(false, w, cx);
                self.handle(Cmd::Organize(Home(Nav::ArchiveAccess)), w, cx);
                self.archive_probe(json!({"action":"delete_project","preview":true}), w, cx);
            }
            9 => {
                let answer = self.archive_reply();
                assert_eq!(
                    answer["data"]["name"], "Archive practice",
                    "{answer} • {}",
                    self.status
                );
                self.archive_probe(apply(answer), w, cx);
            }
            10 => {
                assert_eq!(
                    self.archive_reply()["data"]["applied"],
                    true,
                    "{}",
                    self.status
                );
                self.check_archive_project(true, w, cx);
                self.handle(Cmd::Organize(Home(Nav::Archive(false))), w, cx);
            }
            11 => {
                self.check_archive_project(false, w, cx);
                let prior = *self.api.archive.probe.take().unwrap();
                assert_eq!(prior.revision, self.writer.revision());
                assert_eq!(prior.undo, self.undo.len());
                assert!(Arc::ptr_eq(
                    &prior.active,
                    &self.project().shows[self.selection.show]
                ));
                self.api.stop(w, cx);
                self.page = prior.page;
                self.drawer = prior.drawer;
                self.catalog = prior.catalog;
                self.pool = prior.pool;
                self.organization = prior.organization;
                self.sync(cx);
            }
            _ => unreachable!(),
        }
    }
}
