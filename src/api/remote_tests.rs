//! Both native ends use real loopback WebSockets. Only the window is
//! replaced, with the public query projection and command parser still active.
use super::{Action, Command, PASSWORD, Server, V, json, library, parse, sample};
use crate::{controller::upstream_test_client, remote::Action as Remote};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
fn native_remote_repeated_occurrences_skip_disabled_rows_and_preserve_indices() {
    let mut project = sample();
    let show = Arc::make_mut(&mut project.shows[0]);
    let repeat = show.order()[0].clone();
    show.order()[1]["disabled"] = json!(true);
    show.order().push(repeat);
    let id = show.cues[0].id.clone();
    show.data["slides"][&id]["notes"] = json!("Private");
    show.compile().unwrap();
    let show = &project.shows[0];
    let server = Server::start(0, PASSWORD).unwrap();
    let mut remote = upstream_test_client(([127, 0, 0, 1], server.port).into(), PASSWORD).unwrap();
    let mut index = 0usize;
    let mut stage = 0;
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if let Ok(call) = server.rx.recv_timeout(Duration::from_millis(10)) {
            let action = call.data["action"].as_str().unwrap();
            let data = match action {
                "get_shows" | "get_project" | "get_projects" | "get_show" => {
                    library(action, &call.data, &project, 0).unwrap()
                }
                "get_output" => {
                    json!({"slide":{"id":show.key,"layout":show.layout(),"index":index},"locked":false})
                }
                "index_select_slide" => {
                    let Command::Control(Action::Cue { index: target, .. }) =
                        parse(&call.data, &project, 0).unwrap()
                    else {
                        panic!("Expected occurrence")
                    };
                    assert_ne!(target, 1);
                    index = target;
                    call.reply.send(None).unwrap();
                    continue;
                }
                _ => panic!("Unexpected request {action}"),
            };
            assert!(!data.to_string().contains("Private"));
            call.reply
                .send(Some(json!({"action":action,"data":data})))
                .unwrap();
        }
        if let Some(result) = remote.poll() {
            let (number, text, count, locked) = result.unwrap();
            if count == 0 || text.is_empty() {
                continue;
            }
            assert_eq!(count, 3);
            assert!(!locked);
            match (stage, number, text.as_str()) {
                (0, Some(1), "Welcome") => {
                    remote.send(Remote::Last).unwrap();
                    stage = 1;
                }
                (1, Some(4), "Welcome") => {
                    remote.send(Remote::First).unwrap();
                    stage = 2;
                }
                (2, Some(1), "Welcome") => return,
                _ => {}
            }
        }
    }
    panic!("Controller did not complete stage {stage}, index {index}");
}
