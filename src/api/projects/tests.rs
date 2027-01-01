use super::*;
use crate::{
    Cmd, Show,
    api::{
        tests::{PASSWORD, WAIT, http, response},
        wire::Server,
    },
};
use std::{fs, sync::mpsc};

fn selection() -> Selection {
    let mut p = remote::new_service("Source", Some("local-id")).unwrap();
    p.shows = vec![
        Arc::new(Show::new("First", &[("Intro", "A"), ("Bridge", "B")])),
        Arc::new(Show::new("Last", &[("Last", "C")])),
    ];
    Selection {
        project: p,
        show: 0,
        cue: 1,
    }
}

#[test]
fn strict_commands_reject_untrusted_data_stale_revisions_and_invalid_targets() {
    let selection = selection();
    let p = &selection.project;
    assert!(!handles(&json!({"action":"get_projects"})));
    assert!(!handles(&json!({"action":"delete_project"})));
    for data in [
        json!({"action":"get_projects","scope":"all"}),
        json!({"action":"get_projects","scope":"shelf","limit":300}),
        json!({"action":"get_projects","scope":"shelf","offset":-1}),
        json!({"action":"index_select_project","index":0}),
        json!({"action":"index_select_project","index":"1"}),
        json!({"action":"name_select_project","name":"Wrong input"}),
        json!({"action":"id_select_project","id":"anything","expectedShelfRevision":false}),
        json!({"action":"create_project","name":"Unsafe","id":"../foo"}),
        json!({"action":"create_project","name":"Unsafe","id":"active"}),
        json!({"action":"create_project","name":"Unsafe","id":"local-id"}),
        json!({"action":"create_project","name":"Unsafe","id":crate::id()}),
        json!({"action":"create_project","name":"  ","preview":true}),
        json!({"action":"create_project","name":"x","overwrite":true}),
        json!({"action":"create_project","name":"x","preview":"false"}),
        json!({"action":"rename_project","id":"other","name":"Changed"}),
        json!({"action":"rename_project","id":"active","name":"Changed","expectedRevision":2}),
        json!({"action":"add_to_project","projectId":"active","id":"A","data":{"path":"secret"}}),
        json!({"action":"add_to_project","projectId":"active","id":"A","data":{"type":"audio"}}),
        json!({"action":"add_to_project","projectId":"active","id":"A","data":{"locked":true}}),
        json!({"action":"remove_project_item","id":"other","index":1}),
        json!({"action":"remove_project_item","id":"local-id","index":-1}),
        json!({"action":"remove_project_item","id":"active","index":0.5}),
        json!({"action":"remove_project_item","id":"active","index":1,"callbackUrl":"x"}),
    ] {
        assert!(handles(&data), "{data}");
        assert!(parse(&data, p, 3).is_err(), "{data}");
    }
    assert_eq!(
        parse(&json!({"action":"index_select_project","index":2}), p, 3)
            .unwrap()
            .edit,
        Edit::Open(Target::Index(1))
    );
}

#[test]
fn prepared_row_changes_keep_sections_occurrences_layouts_and_visible_selection() {
    let dir = tempfile::tempdir().unwrap();
    let mut source = selection();
    source.project.set_section(0, Some("Opening")).unwrap();
    let song = Arc::make_mut(&mut source.project.shows[0]);
    let layout = song.layout().to_string();
    song.data["layouts"]["alternate"] = song.data["layouts"][&layout].clone();
    song.data["layouts"]["alternate"]["name"] = json!("Short");
    song.data["layouts"]["alternate"]["slides"]
        .as_array_mut()
        .unwrap()
        .pop();
    let show = song.key.clone();
    let prepare = |s: &Selection, data: V| {
        let r = parse(&data, &s.project, 7)?;
        prepare::plan(dir.path(), s, &r, Instant::now() + WAIT)
    };
    let add = json!({"action":"add_to_project","projectId":"local-id","id":show,"data":{"type":"show","layout":"alternate"}});
    let copied = prepare(&source, add).unwrap().target.unwrap();
    assert_eq!(copied.show, 0);
    assert_eq!(copied.cue, 1);
    assert_eq!(copied.project.shows.len(), 3);
    assert_ne!(copied.project.shows[2].key, show);
    assert_eq!(copied.project.shows[2].layout(), "alternate");
    assert_eq!(copied.project.shows[2].cues.len(), 1);
    assert_eq!(copied.project.section(2), None);
    assert_eq!(source.project.shows.len(), 2);
    let remove =
        json!({"action":"remove_project_item","index":1,"id":"active","expectedShowId":show});
    let next = prepare(&copied, remove.clone()).unwrap().target.unwrap();
    assert_eq!(next.show, 0);
    assert_eq!(next.cue, 0);
    assert_eq!(next.project.shows[0].name(), "Last");
    assert_eq!(next.project.section(0), Some("Opening"));
    assert!(prepare(&next, remove.clone()).is_err());
    let mut locked = source.clone();
    Arc::make_mut(&mut locked.project.shows[0]).data["locked"] = json!(true);
    assert!(prepare(&locked, remove).is_err());
    assert!(
        prepare(
            &locked,
            json!({"action":"add_to_project","projectId":"active","id":show})
        )
        .is_err()
    );
    let mut protected = source.clone();
    Arc::make_mut(protected.project.interchange_data.as_mut().unwrap())["manifest"]["project"]["locked"] =
        json!(true);
    assert!(
        prepare(
            &protected,
            json!({"action":"rename_project","id":"active","name":"No"})
        )
        .is_err()
    );
    let one = Selection {
        project: Project::empty(),
        show: 0,
        cue: 0,
    };
    assert!(
        prepare(
            &one,
            json!({"action":"remove_project_item","id":"active","index":1})
        )
        .is_err()
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn previews_and_cancelled_or_expired_work_never_publish_backups() {
    let dir = tempfile::tempdir().unwrap();
    let s = selection();
    let mut data = json!({"action":"create_project","id":"night","name":"Night","preview":true});
    let req = parse(&data, &s.project, 0).unwrap();
    let preview = prepare::plan(dir.path(), &s, &req, Instant::now() + WAIT).unwrap();
    assert!(preview.archive.is_none() && preview.target.is_none());
    assert_eq!(preview.summary["name"], "Night");
    assert!(!dir.path().join("projects").exists());
    data["preview"] = json!(false);
    let req = parse(&data, &s.project, 0).unwrap();
    assert!(prepare::plan(dir.path(), &s, &req, Instant::now()).is_err());
    drop(prepare::plan(dir.path(), &s, &req, Instant::now() + WAIT).unwrap());
    let folder = dir.path().join("projects");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    let ready = prepare::plan(dir.path(), &s, &req, Instant::now() + WAIT).unwrap();
    assert_eq!(project_id(&ready.target.as_ref().unwrap().project), "night");
    ready.archive.unwrap().publish().unwrap();
    let path = fs::read_dir(&folder)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(path.extension().unwrap(), "fsproject");
    let restored = Project::read(&path).unwrap();
    assert_eq!(restored.name, s.project.name);
    assert_eq!(restored.shows[0].key, s.project.shows[0].key);
}

#[test]
fn mutations_reject_get_and_require_authentication_on_the_loopback_transport() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let headers = format!("Authorization: Bearer {PASSWORD}\r\n");
    let s = selection();
    for body in [
        json!({"action":"id_select_project","id":"x"}),
        json!({"action":"name_select_project","value":"Evening"}),
        json!({"action":"index_select_project","index":1}),
        json!({"action":"create_project","name":"Evening"}),
        json!({"action":"rename_project","id":"active","name":"Morning"}),
        json!({"action":"add_to_project","projectId":"active","id":"x"}),
        json!({"action":"remove_project_item","id":"active","index":1}),
    ] {
        let query = format!("/?action={}", body["action"].as_str().unwrap());
        response(http(port, "GET", &query, &headers, ""), 405);
        let data = body.to_string();
        let h = format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            data.len()
        );
        response(http(port, "POST", "/", &h, &data), 401);
        assert!(server.rx.try_recv().is_err());
        let pending = http(port, "POST", "/", &format!("{headers}{h}"), &data);
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert!(handles(&call.data));
        parse(&call.data, &s.project, 0).unwrap();
        let ack = json!({"action":body["action"],"data":{"applied":true}});
        call.reply.send(Some(ack.clone())).unwrap();
        assert_eq!(response(pending, 200), ack);
    }
}

pub(super) struct Probe {
    initial: Selection,
    screen: crate::Screen,
    undo: crate::history::History,
    redo: crate::history::History,
    page: &'static str,
    drawer: &'static str,
    rx: Option<mpsc::Receiver<Option<V>>>,
}

impl Desk {
    pub(crate) fn project_api_ready(&self) -> bool {
        !self.api.projects.busy
    }
    fn project_probe(&mut self, data: V, w: &mut Window, cx: &mut Context<Self>) {
        let (reply, rx) = mpsc::sync_channel(1);
        self.api.projects.probe.as_mut().unwrap().rx = Some(rx);
        self.queue_project_request(
            Call {
                reply,
                data,
                deadline: Instant::now() + WAIT,
                chat_waiter: None,
            },
            w,
            cx,
        );
    }
    fn project_reply(&mut self) -> V {
        self.api
            .projects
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
    pub(crate) fn exercise_project_api(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        assert!(crate::operator::DATA.get().is_some());
        let rename = json!({"action":"rename_project","id":"active","name":"Morning"});
        let create = json!({"action":"create_project","name":"Night"});
        match step {
            0 => {
                assert!(!self.locked && self.api.server.is_none());
                self.api.server = Some(Server::start(0, PASSWORD).unwrap());
                self.api.projects.probe = Some(Box::new(Probe {
                    initial: self.selection.clone(),
                    screen: std::mem::take(&mut self.screen),
                    page: self.page,
                    drawer: self.drawer,
                    undo: std::mem::take(&mut self.undo),
                    redo: std::mem::take(&mut self.redo),
                    rx: None,
                }));
                self.page = "Show";
                self.drawer = "";
                self.menu = "";
                self.popup = None;
                self.marks = Default::default();
                self.leave_project_home();
                self.selection = selection();
                self.changed(w, cx);
                let song = self.selection.project.shows[0].clone();
                self.screen.take(&song, 1);
                self.project_probe(json!({"action":"add_to_project","projectId":"active","id":song.key,"preview":true}),w,cx);
            }
            1 => {
                let reply = self.project_reply();
                assert_eq!(reply["data"]["count"], 3, "{reply}");
                assert_eq!(reply["data"]["applied"], false);
                assert_eq!(self.project().shows.len(), 2);
                assert_eq!(self.undo.len(), 0);
                self.project_probe(json!({"action":"add_to_project","projectId":"local-id","id":self.show().key,"expectedRevision":reply["data"]["revision"]}),w,cx);
            }
            2 => {
                let reply = self.project_reply();
                assert_eq!(reply["data"]["applied"], true, "{reply}");
                assert_eq!(self.project().shows.len(), 3);
                assert_eq!(self.selection.cue, 1);
                assert_eq!(self.screen.current.as_ref().unwrap().text.as_str(), "B");
                self.handle(Cmd::Undo(false), w, cx);
                assert_eq!(self.project().shows.len(), 2);
                self.handle(Cmd::Undo(true), w, cx);
                assert_eq!(reply["data"]["showId"], self.project().shows[2].key);
                self.project_probe(
                    json!({"action":"remove_project_item","id":"active","index":1}),
                    w,
                    cx,
                );
                assert_eq!(self.project_reply()["status"], 400);
                self.project_probe(json!({"action":"remove_project_item","id":"active","index":3,"expectedShowId":reply["data"]["showId"]}),w,cx);
            }
            3 => {
                let reply = self.project_reply();
                assert_eq!(reply["data"]["count"], 2, "{reply}");
                self.project_probe(rename, w, cx);
                assert!(self.api.projects.busy);
                self.writer.enqueue(self.project());
            }
            4 => {
                assert_eq!(self.project_reply()["error"], CHANGED);
                assert_eq!(self.project().name, "Source");
                self.locked = true;
                self.project_probe(rename.clone(), w, cx);
                assert_eq!(self.project_reply()["status"], 423);
                self.locked = false;
                self.editor.styled = true;
                self.project_probe(rename.clone(), w, cx);
                assert_eq!(self.project_reply()["status"], 423);
                self.editor.styled = false;
                self.project_probe(create, w, cx);
                assert_eq!(self.project_reply()["status"], 400);
                self.screen = Default::default();
                self.project_probe(rename, w, cx);
            }
            5 => {
                let reply = self.project_reply();
                assert_eq!(reply["data"]["name"], "Morning", "{reply}");
                assert_eq!(self.project().name, "Morning");
                self.project_probe(
                    json!({"action":"create_project","name":"Night","preview":true}),
                    w,
                    cx,
                );
            }
            6 => {
                let reply = self.project_reply();
                assert_eq!(reply["data"]["name"], "Night", "{reply}");
                assert!(reply["data"].get("projectId").is_none());
                assert_eq!(self.project().name, "Morning");
                self.project_probe(create, w, cx);
            }
            7 => {
                let reply = self.project_reply();
                assert_eq!(reply["data"]["applied"], true, "{reply}");
                assert_eq!(self.project().name, "Night");
                self.handle(Cmd::Undo(false), w, cx);
                assert_eq!(self.project().name, "Morning");
                self.project_probe(
                    json!({"action":"rename_project","id":"active","name":"Rejected"}),
                    w,
                    cx,
                );
                assert!(self.api.projects.busy);
                self.api.stop(w, cx);
            }
            8 => {
                assert_eq!(self.project_reply()["error"], EXPIRED);
                assert_eq!(self.project().name, "Morning");
                let original = *self.api.projects.probe.take().unwrap();
                self.selection = original.initial;
                self.screen = original.screen;
                self.undo = original.undo;
                self.redo = original.redo;
                self.page = original.page;
                self.drawer = original.drawer;
                self.api.projects = Default::default();
                self.changed(w, cx);
                self.sync(cx);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn protected_services_allow_safe_switches_but_no_in_place_changes() {
    for flag in ["locked", "readOnly", "gpuiProtected"] {
        let dir = tempfile::tempdir().unwrap();
        let mut s = selection();
        let setup = |s: &mut Selection, v: V| {
            Arc::make_mut(s.project.interchange_data.as_mut().unwrap())["manifest"]["project"]
                [flag] = v;
        };
        setup(&mut s, json!(true));
        for cmd in [
            json!({"action":"rename_project","id":"active","name":"No"}),
            json!({"action":"remove_project_item","id":"active","index":1}),
            json!({"action":"add_to_project","projectId":"active","id":s.project.shows[0].key}),
        ] {
            let req = parse(&cmd, &s.project, 0).unwrap();
            assert!(prepare::plan(dir.path(), &s, &req, Instant::now() + WAIT).is_err());
        }
        let switch = parse(
            &json!({"action":"create_project","name":"Next"}),
            &s.project,
            0,
        )
        .unwrap();
        let ready = prepare::plan(dir.path(), &s, &switch, Instant::now() + WAIT).unwrap();
        ready.archive.unwrap().publish().unwrap();
        let path = fs::read_dir(dir.path().join("projects"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let restored = Project::read(&path).unwrap();
        assert_eq!(restored.interchange_data, s.project.interchange_data);
        setup(&mut s, json!("false"));
        assert!(prepare::plan(dir.path(), &s, &switch, Instant::now() + WAIT).is_err());
    }
}
