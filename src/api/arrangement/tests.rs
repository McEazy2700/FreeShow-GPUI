mod advance;

use super::{
    Operation,
    model::{locate, prepare, remap},
    parse,
};
use crate::{
    Cmd, Desk, Project, Selection, Show,
    api::{
        tests::{PASSWORD, WAIT, http, response},
        wire::Server,
    },
    json,
};
use gpui::{Context, Window};
use std::sync::Arc;

// Flat positions A B C A B correspond to root positions 0 0 1 2 2.
fn song() -> Show {
    let mut show = Show::new("Linked", &[("Verse", "A"), (".", "B"), ("Bridge", "C")]);
    let root = show.cues[0].id.clone();
    let child = show.cues[1].id.clone();
    show.data["slides"][&root]["children"] = json!([[child,{"extra":"keep"}]]);
    show.order().remove(1);
    show.order()[0]["children"][&child] = json!({"notes":"keep"});
    let mut repeat = show.order()[0].clone();
    repeat["children"][&child]["extra"] = json!(42);
    repeat["actions"] = json!({"test":"preserve"});
    show.order().push(repeat);
    show.data["layouts"]["alternate"] = show.data["layouts"][show.layout()].clone();
    show.data["layouts"]["short"] = json!({"name":"Short","slides":[{"id":root}]});
    show.compile().unwrap();
    show
}

fn toggle(index: usize) -> Operation {
    Operation::Disable {
        index,
        layout: None,
        value: None,
    }
}

#[test]
fn malformed_or_dangerous_targets_are_not_coerced_to_active() {
    for cmd in [
        json!({"action":"disable_slide","index":0,"showID":"wrong"}),
        json!({"action":"disable_slide","index":0,"layoutId":null}),
        json!({"action":"disable_slide","index":0,"value":"toggle"}),
        json!({"action":"disable_slide","index":0,"value":0}),
        json!({"action":"disable_slide","index":null}),
        json!({"action":"disable_slide","index":20000}),
        json!({"action":"disable_slide","index":2.1}),
        json!({"action":"disable_slide","index":-1}),
        json!({"action":"change_layout","layoutId":"other"}),
        json!({"action":"change_layout","layoutId":"other","showId":""}),
        json!({"action":"add_group","showId":"active","groupId":"\n"}),
        json!({"action":"rearrange_groups","showId":"active","from":0,"to":"2"}),
    ] {
        assert!(parse(&cmd).is_err(), "{cmd}");
    }
    let cmd = parse(&json!({"action":"disable_slide","index":0,"value":"false"})).unwrap();
    assert_eq!(cmd.show, "active");
    assert_eq!(
        cmd.op,
        Operation::Disable {
            index: 0,
            value: Some(false),
            layout: None
        }
    );
}

#[test]
fn linked_child_and_parent_flags_are_local_to_the_occurrence_and_layout() {
    let s = song();
    let off = prepare(&s, &toggle(4)).unwrap().unwrap();
    assert!(off.cues[4].disabled && !off.cues[1].disabled);
    assert_eq!(off.options(&off.cues[4])["extra"], 42);
    let parent = prepare(&off, &toggle(3)).unwrap().unwrap();
    assert!(parent.cues[3].disabled && parent.cues[4].disabled);
    assert!(prepare(&parent, &toggle(4)).is_err());
    let restored = prepare(&parent, &toggle(3)).unwrap().unwrap();
    assert!(restored.cues[4].disabled && !restored.cues[3].disabled);
    let alt = Operation::Disable {
        index: 1,
        value: Some(true),
        layout: Some("alternate".into()),
    };
    let changed = prepare(&restored, &alt).unwrap().unwrap();
    assert_eq!(changed.layout(), s.layout());
    assert!(!changed.cues[1].disabled);
    assert!(prepare(&changed, &alt).unwrap().is_none());
    let switched = prepare(&changed, &Operation::Layout("alternate".into()))
        .unwrap()
        .unwrap();
    assert!(switched.cues[1].disabled && !switched.cues[4].disabled);
    assert_eq!(switched.options(&switched.cues[1])["notes"], "keep");
    assert!(prepare(&s, &toggle(5)).is_err());
}

#[test]
fn group_moves_carry_occurrence_options_and_bare_links_do_not_clone_actions() {
    let s = song();
    let op = Operation::Move { from: 2, to: 0 };
    let moved = prepare(&s, &op).unwrap().unwrap();
    for (i, dest) in [2, 3, 4, 0, 1].into_iter().enumerate() {
        assert_eq!(remap(&s, &moved, &op, i), Some(dest));
    }
    assert_eq!(moved.options(&moved.cues[1])["extra"], 42);
    assert_eq!(moved.options(&moved.cues[0])["actions"]["test"], "preserve");
    let back = Operation::Move { from: 0, to: 2 };
    let restored = prepare(&moved, &back).unwrap().unwrap();
    assert_eq!(restored.data["layouts"], s.data["layouts"]);
    assert_eq!(remap(&moved, &restored, &back, 3), Some(1));
    assert!(prepare(&s, &Operation::Move { from: 1, to: 3 }).is_err());
    assert!(
        prepare(&s, &Operation::Move { from: 1, to: 1 })
            .unwrap()
            .is_none()
    );
    let short = Operation::Layout("short".into());
    let trimmed = prepare(&s, &short).unwrap().unwrap();
    assert_eq!(remap(&s, &trimmed, &short, 1), Some(1));
    assert_eq!(remap(&s, &trimmed, &short, 4), None);
    let added = prepare(&moved, &Operation::Add(s.cues[0].id.clone()))
        .unwrap()
        .unwrap();
    assert_eq!(added.cues.len(), 7);
    assert_eq!(added.options(&added.cues[5]), &json!({"id":s.cues[0].id}));
    assert!(added.options(&added.cues[6]).is_null());
    assert!(prepare(&s, &Operation::Add(s.cues[1].id.clone())).is_err());
    assert!(
        prepare(&trimmed, &Operation::Add(s.cues[2].id.clone()))
            .unwrap()
            .is_some()
    );
}

#[test]
fn locked_damaged_and_ambiguous_references_fail_before_writes() {
    let mut p = Project::empty();
    let show = Arc::new(song());
    let key = &show.key;
    p.shows[0] = show.clone();
    assert_eq!(locate(&p, 0, "active").unwrap(), 0);
    assert!(locate(&p, 0, "other").is_err());
    for data in [
        json!({"manifest":{"project":{"locked":true}}}),
        json!({"entries":{(key):{"entry":{"locked":"false"}}}}),
        json!({"entries":{(key):{"entry":{"type":"image"}}}}),
        json!({"entries":{(key):{"entry":{"locked":true}}}}),
    ] {
        p.interchange_data = Some(Arc::new(data));
        assert!(locate(&p, 0, key).is_err());
    }
    p.interchange_data = None;
    p.shows.push(show.clone());
    assert!(locate(&p, 0, key).is_err());
    for target in 0..8 {
        let mut s = (*show).clone();
        let first = &show.cues[0].id;
        let child = &show.cues[1].id;
        match target {
            0 => s.data["locked"] = json!(true),
            1 => s.data["layouts"][show.layout()]["locked"] = json!(true),
            2 => s.order()[0]["locked"] = json!(true),
            3 => s.order()[0]["children"][child]["locked"] = json!(true),
            4 => s.data["slides"][first]["children"][0][1]["locked"] = json!(true),
            5 => s.data["slides"][child]["items"][0]["locked"] = json!(true),
            6 => s.data["slides"][first]["children"] = json!([child, child]),
            _ => s.data["slides"][first]["children"] = json!([false]),
        }
        assert!(prepare(&s, &toggle(0)).is_err(), "{target}");
        assert!(
            prepare(&s, &Operation::Move { from: 2, to: 0 }).is_err(),
            "{target}"
        );
    }
    let mut s = (*show).clone();
    s.data["layouts"]["alternate"]["locked"] = json!(true);
    assert!(prepare(&s, &Operation::Layout("alternate".into())).is_err());
    assert!(
        prepare(
            &s,
            &Operation::Disable {
                layout: Some("alternate".into()),
                index: 0,
                value: None
            }
        )
        .is_err()
    );
}

#[test]
fn mutations_require_authenticated_post_on_the_rest_listener() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let auth = format!("Authorization: Bearer {PASSWORD}\r\n");
    for cmd in [
        json!({"action":"disable_slide","index":0}),
        json!({"action":"set_next_slide_timer","value":7}),
        json!({"action":"change_layout","showId":"active","layoutId":"short"}),
        json!({"action":"add_group","showId":"active","groupId":"a"}),
        json!({"action":"rearrange_groups","showId":"active","from":1,"to":0}),
    ] {
        let target = format!("/?action={}", cmd["action"].as_str().unwrap());
        response(http(port, "GET", &target, &auth, ""), 405);
        let body = cmd.to_string();
        let headers = format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        response(http(port, "POST", "/", &headers, &body), 401);
        assert!(server.rx.try_recv().is_err());
        let socket = http(port, "POST", "/", &format!("{auth}{headers}"), &body);
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(call.data, cmd);
        parse(&call.data).unwrap();
        call.reply.send(None).unwrap();
        response(socket, 204);
    }
}

impl Desk {
    pub(crate) fn exercise_api_arrangement(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        assert!(!self.locked && self.api.server.is_none());
        let saved = (
            self.selection.clone(),
            self.screen.clone(),
            self.page,
            std::mem::take(&mut self.undo),
            std::mem::take(&mut self.redo),
            self.advance_on_end,
        );
        let mut project = Project::empty();
        let first = Arc::new(song());
        let second = Arc::new(song());
        project.shows = vec![first.clone(), second.clone()];
        self.selection = Selection {
            project,
            show: 0,
            cue: 4,
        };
        self.screen = Default::default();
        self.page = "Show";
        self.changed(w, cx);
        self.screen.take(&first, 4);
        let live = self.screen.current.clone().unwrap();
        let reorder = json!({"action":"rearrange_groups","showId":"active","from":2,"to":0});
        self.page = "Edit";
        assert!(self.api_request(&reorder, w, cx).is_err());
        self.page = "Show";
        self.locked = true;
        assert!(self.api_request(&reorder, w, cx).is_err());
        self.locked = false;
        self.advance_on_end = true;
        assert!(self.api_request(&reorder, w, cx).is_err());
        self.advance_on_end = false;
        self.editor.styled = true;
        assert!(self.api_request(&reorder, w, cx).is_err());
        self.editor.styled = false;
        let layout = |id: &str| json!({"action":"change_layout","showId":"active","layoutId":id});
        assert!(self.api_request(&layout("short"), w, cx).is_err());
        assert_eq!(self.undo.len(), 0);
        assert!(self.api_request(&reorder, w, cx).unwrap().is_none());
        assert_eq!(self.screen.position, Some((first.key.clone(), 1)));
        assert_eq!(self.selection.cue, 1);
        assert_eq!(self.undo.len(), 1);
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(self.show().data, first.data);
        assert_eq!(self.selection.cue, 4);
        self.handle(Cmd::Undo(true), w, cx);
        assert_eq!(self.selection.cue, 1);
        assert_eq!(self.show().options(self.cue())["extra"], 42);
        let disable = json!({"action":"disable_slide","index":1,"value":true});
        for _ in 0..2 {
            self.api_request(&disable, w, cx).unwrap();
        }
        assert!(self.cue().disabled);
        assert_eq!(self.undo.len(), 2);
        self.api_request(&layout("alternate"), w, cx).unwrap();
        assert_eq!(self.show().layout(), "alternate");
        let add = json!({"action":"add_group","showId":second.key,"groupId":second.cues[0].id});
        self.api_request(&add, w, cx).unwrap();
        assert_eq!(self.project().shows[1].cues.len(), 7);
        assert_eq!(self.selection.show, 0);
        assert_eq!(self.show().cues.len(), 5);
        assert_eq!(self.undo.len(), 4);
        assert!(Arc::ptr_eq(&live, self.screen.current.as_ref().unwrap()));
        self.check_layout_advance(w, cx);
        (
            self.selection,
            self.screen,
            self.page,
            self.undo,
            self.redo,
            self.advance_on_end,
        ) = saved;
        self.changed(w, cx);
        self.sync(cx);
    }
}
