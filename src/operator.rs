//! End-to-end exercise of the real presenter, window manager, input and data path.
//! Run in a dedicated process because GPUI owns the platform event loop.
use super::Desk;
use super::{Arc, Cmd::*, Duration, Instant, PathBuf, Project, Show, home, json, launch, save};
use gpui::{Keystroke, Timer};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

pub(super) static DATA: OnceLock<PathBuf> = OnceLock::new();

#[test]
#[ignore = "requires a desktop and graphics driver"]
fn operator_windows() {
    let folder = tempfile::tempdir().unwrap();
    DATA.set(folder.path().into()).unwrap();
    let path = folder.path().join("exercise.show");
    let mut show = Show::new(
        "Rehearsal",
        &[
            ("Intro", "Welcome"),
            ("Verse", "Original"),
            ("Break", "Skip"),
            ("End", "Thank you"),
        ],
    );
    show.order()[2]["disabled"] = json!(true);
    let repeated = show.order()[1].clone();
    show.order().push(repeated);
    let id = show.cues[1].id.clone();
    let clip = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/motion.mp4");
    show.data["media"]["clip"] = json!({"path":clip,"loop":false,"muted":true});
    show.order()[3]["background"] = json!("clip");
    show.order()[3]["actions"] = json!({"clearOverlays":true});
    show.order()[1]["transition"] =
        json!({"type":"slide","duration":250,"custom":{"direction":"right_left"}});

    show.data["slides"][&id]["notes"] = json!("Private stage note");
    save(&path, &show.export().unwrap()).unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let completed = done.clone();
    launch(vec![path], move |desk, window, cx| {
        let handle = window.window_handle();
        cx.spawn(async move |cx| {
            #[cfg(windows)]
            let mut pixel_check: Option<std::process::Child> = None;
            #[cfg(windows)]
            let mut recording_probe = crate::recording::Probe::default();
            let mut step = 0;
            let started = Instant::now();
            let mut advanced = started;
            loop {
                Timer::after(Duration::from_millis(110)).await;
                assert!(
                    started.elapsed() < Duration::from_secs(240) && advanced.elapsed() < Duration::from_secs(35),
                    "Window test stalled at {step}"
                );
                // Keep pumping GPUI while PrintWindow requests the two
                // HWNDs owned by this test. Never capture the desktop.
                #[cfg(windows)]
                if step == 9 && std::env::var_os("FREESHOW_WINDOWS_PIXELS").is_some() {
                    if let Some(check) = pixel_check.as_mut() {
                        let Some(result) = check.try_wait().unwrap() else {
                            continue;
                        };
                        assert!(result.success(), "Output pixel check failed");
                    } else {
                        let handles = desk.read_with(cx, |d, _| d.outputs.clone()).unwrap();
                        let mut ids = vec![];
                        for handle in handles.into_iter().take(2) {
                            let id = handle
                                .unwrap()
                                .update(cx, |_, window, _| {
                                    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                                    let RawWindowHandle::Win32(h) =
                                        HasWindowHandle::window_handle(&*window).unwrap().as_raw()
                                    else {
                                        panic!("Expected Windows output")
                                    };
                                    h.hwnd.get()
                                })
                                .unwrap();
                            ids.push(id.to_string());
                        }
                        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
                        pixel_check = Some(
                            std::process::Command::new("pwsh")
                                .current_dir(root)
                                .args([
                                    "-NoLogo",
                                    "-NoProfile",
                                    "-NonInteractive",
                                    "-File",
                                    "scripts/windows-outputs.ps1",
                                    &ids[0],
                                    &ids[1],
                                ])
                                .spawn()
                                .unwrap(),
                        );
                        continue;
                    }
                }
                let advance = handle
                    .update(cx, |_, w, cx| {
                        #[cfg(windows)]
                        if step == 9 && pixel_check.is_some()
                            && !desk.update(cx, |d,cx| recording_probe.advance(d,w,cx)) {
                            return false;
                        }
                        if (267..=270).contains(&step) && !desk.read(cx).pool_ready() { return false; }
                        if (272..=279).contains(&step) && !desk.read(cx).project_api_ready() { return false; }
                        if (281..=288).contains(&step) && !desk.read(cx).usage_ready(step-280) { return false; }
                        if (290..=300).contains(&step) && !desk.read(cx).archive_ready() { return false; }
                        if (302..=308).contains(&step) && !desk.read(cx).thumbnails_ready() { return false; }
                        if step == 217 && !desk.read(cx).performance_ready() {
                            return false;
                        }
                        if step == 0 && desk.read(cx).show().name() != "Rehearsal" {
                            return false;
                        }
                        if matches!(step, 54 | 55 | 57) && !desk.read(cx).scripture_ready() {
                            return false;
                        }
                        if ((86..=90).contains(&step) || (177..=180).contains(&step))
                            && !desk.read(cx).catalog_ready()
                        {
                            return false;
                        }
                        if ((102..=109).contains(&step) || (256..=265).contains(&step)) && !desk.read(cx).organization_ready() {
                            return false;
                        }
                        if (114..=120).contains(&step) && !desk.read(cx).quick_ready() {
                            return false;
                        }
                        if (122..=124).contains(&step) && !desk.read(cx).preview_ready(step) {
                            return false;
                        }
                        if (128..=135).contains(&step) && !desk.read(cx).catalog_ready() {
                            return false;
                        }
                        if step == 18 && desk.read(cx).screen.motion.is_none() {
                            assert!(desk.read(cx).decoder.is_some(), "{}", desk.read(cx).status);
                            return false;
                        }
                        if step == 190 && desk.read(cx).replacement_pending(){return false;}
                        if step == 19 && desk.read(cx).selection.cue != 4 {
                            return false;
                        }
                        if (310..=311).contains(&step) && !desk.read(cx).service_test_ready() {
                            return false;
                        }
                        eprintln!("Operator step {step}");
                        let key = match step {
                            1 => Some("ctrl-o"),
                            3 | 5 | 7 => Some("right"),
                            4 | 6 => Some("l"),
                            8 => Some("left"),
                            16 => Some("."),
                            170 => Some("end"),
                            171..=173 => Some("shift-left"),
                            174 => Some("ctrl-u"),
                            _ => None,
                        };
                        if let Some(key) = key {
                            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                            return true;
                        }
                        desk.update(cx, |d, cx| {
                                let live = |d: &Desk| d.screen.position.as_ref().map(|v| v.1);
                                match step {
                                    0 => {
                                        assert_eq!(d.show().cues.len(), 5);
                                        assert!(d.screen.current.is_none());
                                        d.controls_check(w, cx);
                                        d.exercise_midi(w, cx);
                                        d.timeline_check(w, cx);
                                        d.camera_check(w, cx);
                                        d.playlists_check(w, cx);
                                        d.obs_check(w, cx);
                                        d.shortcuts_check(w, cx);
                                        d.canvas_check(w, cx);
                                        d.layers_check(w, cx);
                                        d.api_check(w, cx);
                                        d.exercise_project_rows(w,cx);
                                        d.exercise_api_arrangement(w,cx);
                                        d.exercise_transpose(w, cx);
                                        d.exercise_content_api(w, cx);
                                        d.change_variable_check(w, cx);
                                        d.captions_check(w, cx);
                                        d.exercise_focus_mode(w, cx);
                                        d.macros_check(w, cx);
                                        d.exercise_macro_api(w, cx);
                                        d.handle(Take(0), w, cx);
                                        d.dynamic_check();
                                        d.variables_check(w, cx);
                                        d.indicators_check(w,cx);
                                    }
                                    2 => {
                                        assert!(d.outputs[0].is_some(), "{}", d.status);
                                        d.handle(ToggleOutput(true), w, cx);
                                    }
                                    9 => {
                                        d.exercise_guide(w,cx);
                                        d.exercise_live_controller(w,cx);
                                        d.exercise_record_picker(w,cx);
                                        assert_eq!(live(d), Some(1));
                                        for (i, slot) in d.outputs.iter().enumerate() {
                                            let output =
                                                slot.expect("window missing").read(cx).unwrap();
                                            assert_eq!(output.stage, i == 1);
                                            let scene = &output.scene;
                                            let current = scene.current.as_ref().unwrap();
                                            assert_eq!(current.text, "Original");
                                            assert_eq!(current.notes, "Private stage note");
                                            assert_eq!(
                                                scene.next.as_ref().unwrap().text,
                                                "Thank you"
                                            );
                                        }
                                        d.handle(Page("Edit"), w, cx);
                                    }
                                    10 => {
                                        assert_eq!(d.editor.transitions[0].kind, "slide");
                                        d.handle(TransitionEdit(false, "direction"), w, cx);
                                        d.editor.body.update(cx, |f, cx| {
                                            f.set_value("Updated\nline two", w, cx)
                                        });
                                        d.handle(Apply, w, cx);
                                        assert_eq!(d.show().cues[4].text, "Updated\nline two");
                                        assert_eq!(
                                            d.screen.current.as_ref().unwrap().text,
                                            "Original"
                                        );
                                    }
                                    11 => {
                                        d.handle(Undo(false), w, cx);
                                        assert_eq!(d.cue().text, "Original");
                                    }
                                    12 => {
                                        d.handle(Undo(true), w, cx);
                                        assert_eq!(d.cue().text, "Updated\nline two");
                                        d.handle(Page("Show"), w, cx);
                                    }
                                    13 => {
                                        d.handle(Take(4), w, cx);
                                        assert_eq!(
                                            d.screen.current.as_ref().unwrap().text,
                                            "Updated\nline two"
                                        );
                                    }
                                    14 => {
                                        d.handle(Overlay(0), w, cx);
                                        assert!(!d.screen.overlay.is_empty());
                                    }
                                    15 => {
                                        d.handle(StartTimer, w, cx);
                                        assert!(d.screen.timer.is_some());
                                    }
                                    17 => {
                                        for out in d.outputs.iter().flatten() {
                                            let scene = &out.read(cx).unwrap().scene;
                                            assert!(
                                                scene.current.is_none()
                                                    && scene.overlay.is_empty()
                                                    && scene.timer.is_none()
                                            );
                                        }
                                        d.writer.flush().unwrap();
                                        let p =
                                            Project::read(&home().join("session.json")).unwrap();
                                        let saved = p.shows.last().unwrap();
                                        assert_eq!(saved.cues[1].text, "Updated\nline two");
                                        assert_eq!(saved.cues[4].text, saved.cues[1].text);
                                        assert_eq!(saved.cues[1].notes, "Private stage note");
                                        assert_eq!(
                                            saved.transitions(&saved.cues[1])[0].direction,
                                            "bottom_top"
                                        );
                                        // Arm only for the playback test. A slow renderer can take
                                        // longer than this 1.5 s fixture during keyboard navigation.
                                        d.handle(Page("Edit"), w, cx);
                                        d.handle(Take(3), w, cx);
                                        d.handle(Attach(crate::bindings::Binding::Advance), w, cx);
                                        assert!(
                                            crate::actions::Actions::read(d.show(), d.cue())
                                                .next_after_media
                                        );
                                        d.handle(Page("Show"), w, cx);
                                        d.handle(Overlay(0), w, cx);
                                        d.handle(Take(3), w, cx);
                                        assert!(d.screen.overlay.is_empty());
                                        // A slow GPU can deliver the last frame before the next
                                        // test step. Hold the cue until we inspect the output.
                                        d.handle(Lock, w, cx);
                                        assert!(d.locked);
                                    }
                                    18 => {
                                        let out = d.outputs[0].unwrap().read(cx).unwrap();
                                        assert!(out.scene.motion.is_some());
                                        assert_eq!(live(d), Some(3));
                                        d.handle(Lock, w, cx);
                                        assert!(!d.locked);
                                    }
                                    19 => {
                                        assert_eq!(
                                            d.screen.current.as_ref().unwrap().text,
                                            "Updated\nline two"
                                        );
                                        assert!(d.decoder.is_none() && d.screen.motion.is_none());
                                        d.handle(ToggleOutput(true), w, cx);
                                    }
                                    20 => {
                                        d.handle(ToggleOutput(false), w, cx);
                                        assert!(d.outputs.iter().all(Option::is_none));
                                    }
                                    21..=27 => {
                                        let mode = crate::views::Mode::ALL[step - 21];
                                        d.handle(ViewMode(mode), w, cx);
                                        assert_eq!(crate::views::Preferences::read().mode, mode);
                                        assert_eq!(live(d), Some(4));
                                    }
                                    28..=34 => {
                                        let page = [
                                            "Stage", "Draw", "Settings", "Controls", "Calendar",
                                            "Timers", "Show",
                                        ][step - 28];
                                        d.handle(Page(page), w, cx);
                                        assert_eq!(d.page, page);
                                    }
                                    35..=41 => {
                                        let drawer = [
                                            "Shows",
                                            "Media",
                                            "Audio",
                                            "Overlays",
                                            "Templates",
                                            "Scripture",
                                            "Timers",
                                        ][step - 35];
                                        d.handle(Drawer(drawer), w, cx);
                                        assert_eq!(d.drawer, drawer);
                                        assert_eq!(live(d), Some(4));
                                    }
                                    42..=46 => d.exercise_stage(step - 42, w, cx),
                                    47..=52 => d.exercise_planner(step - 47, w, cx),
                                    53..=57 => d.exercise_scripture(step - 53, w, cx),
                                    58 => {
                                        d.handle(Page("Show"), w, cx);
                                        d.handle(Select(0), w, cx);
                                        d.order
                                            .name
                                            .update(cx, |f, cx| f.set_value("Opening", w, cx));
                                        d.handle(Section(false), w, cx);
                                        assert_eq!(d.project().section(0), Some("Opening"));
                                        d.handle(Fold(0), w, cx);
                                        assert_eq!(d.order.rows.len(), 1);
                                    }
                                    59 => {
                                        d.handle(Fold(0), w, cx);
                                        assert!(d.order.rows.len() > 1);
                                        d.handle(Section(true), w, cx);
                                        assert_eq!(d.project().section(0), None);
                                    }
                                    60..=63 => d.exercise_displays(step - 60, w, cx),
                                    64..=68 => d.exercise_chords(step - 64, w, cx),
                                    69..=74 => d.exercise_drawing(step - 69, w, cx),
                                    75..=79 => d.exercise_overlays(step - 75, w, cx),
                                    80..=84 => d.exercise_styles(step - 80, w, cx),
                                    85..=90 => d.exercise_catalog(step - 85, w, cx),
                                    91..=95 => d.exercise_animation(step - 91, w, cx),
                                    96..=100 => d.exercise_themes(step - 96, w, cx),
                                    101..=109 => d.exercise_organization(step - 101, w, cx),
                                    110 => {
                                        d.handle(New, w, cx);
                                        d.editor.body.update(cx, |field, cx| {
                                            field.set_value("Review deck", w, cx)
                                        });
                                        d.editor.notes.update(cx, |field, cx| {
                                            field.set_value("For the operator", w, cx)
                                        });
                                        d.handle(CopySlide, w, cx);
                                    }
                                    111 => {
                                        let before = d.show().cues.len();
                                        d.handle(PasteSlide, w, cx);
                                        assert_eq!(d.show().cues.len(), before + 1, "{}", d.status);
                                        assert_eq!(d.cue().text, "Review deck");
                                        assert_eq!(d.cue().notes, "For the operator");
                                        assert_ne!(d.show().cues[0].id, d.cue().id);
                                    }
                                    112 => {
                                        let before = d.show().cues.len();
                                        d.handle(CutSlide, w, cx);
                                        assert_eq!(d.show().cues.len(), before - 1, "{}", d.status);
                                        d.handle(Undo(false), w, cx);
                                        assert_eq!(d.show().cues.len(), before);
                                    }
                                    113..=120 => d.exercise_quick_edit(step - 113, w, cx),
                                    121..=126 => d.exercise_preview(step, w, cx),
                                    127..=135 => d.exercise_migration(step - 127, w, cx),
                                    136..=142 => d.exercise_scenes(step - 136, w, cx),
                                    143..=168 => d.exercise_effects(step - 143, w, cx),
                                    169 => {
                                        d.handle(New, w, cx);
                                        assert_eq!(d.page, "Edit");
                                        d.editor.body.update(cx, |f, cx| {
                                            f.set_value("First 🌿 red", w, cx);
                                            f.focus(w, cx);
                                        });
                                    }
                                    175 => {
                                        d.handle(Color(0xff426d), w, cx);

                                        d.handle(Apply, w, cx);
                                        let runs = &d.show().data["slides"][&d.cue().id]["items"]
                                            [0]["lines"][0]["text"];
                                        assert_eq!(
                                            runs[0]["value"], "First 🌿 ",
                                            "{} {runs}",
                                            d.status
                                        );
                                        assert_eq!(runs[1]["value"], "red");
                                        assert!(
                                            runs[1]["style"].as_str().unwrap().contains("#ff426d")
                                        );
                                        assert!(
                                            runs[1]["style"]
                                                .as_str()
                                                .unwrap()
                                                .contains("underline")
                                        );
                                        assert!(
                                            !runs[0]["style"]
                                                .as_str()
                                                .unwrap()
                                                .contains("underline")
                                        );
                                    }
                                    176..=180 => d.exercise_songbooks(step - 176, w, cx),
                                    181 => {
                                        d.handle(Page("Edit"),w,cx);
                                        d.chart_grid.update(cx,|f,cx|f.set_value("North: 60\nSouth: 40",w,cx));
                                        d.handle(Chart(None, "bar"),w,cx);
                                    }
                                    182 => {
                                        let i=d.cue().layers.last().unwrap().item;
                                        assert_eq!(d.show().data["slides"][&d.cue().id]["items"][i]["chart"]["type"],"bar","{}",d.status);
                                        d.handle(LoadChart(i),w,cx);
                                        d.chart_hole.update(cx,|f,cx|f.set_value("45",w,cx));
                                        d.handle(Chart(Some(i),"pie"),w,cx);
                                    }
                                    183 => {
                                        let i=d.cue().layers.last().unwrap().item;
                                        let chart=&d.show().data["slides"][&d.cue().id]["items"][i]["chart"];
                                        assert_eq!(chart["type"],"pie","{}",d.status);
                                        assert_eq!(chart["holeSize"].as_f64(),Some(45.));
                                        assert!(chart["data"].as_str().unwrap().contains("North"));
                                        d.handle(RemoveWidget(i),w,cx);
                                        assert!(d.cue().layers.iter().all(|l|l.item!=i));
                                        d.handle(Undo(false),w,cx);
                                        assert_eq!(d.cue().layers.last().unwrap().item,i);
                                    }
                                    184..=188 => d.exercise_shapes(step - 184, w, cx),
                                    189..=191 => d.exercise_replace(step-189,w,cx),
                                    192..=196 => d.exercise_profiles(step - 192, w, cx),
                                    197..=199 => d.exercise_symbols(step-197,w,cx),
                                    200..=202 => d.exercise_locale(step - 200, w, cx),
                                    203..=206 => d.exercise_chat(step-203,w,cx),
                                    207 => {
                                        d.remote=Some(crate::remote::Remote::bind("127.0.0.1".parse().unwrap()).unwrap());
                                        d.handle(Drawer("Functions"),w,cx);
                                        assert!(!d.remote.as_ref().unwrap().sharing());
                                    }
                                    208 => {
                                        d.handle(ToggleRemoteList,w,cx);
                                        assert!(d.remote.as_ref().unwrap().sharing(),"{}",d.status);
                                    }
                                    209 => {
                                        d.handle(ToggleRemoteList,w,cx);
                                        assert!(!d.remote.as_ref().unwrap().sharing());
                                        d.handle(ToggleRemote,w,cx);
                                        assert!(d.remote.is_none());
                                        d.handle(Drawer("Functions"),w,cx);
                                    }
                                    210 => {
                                        d.handle(Menu("File"),w,cx);
                                        assert_eq!(d.menu,"File");
                                    }
                                    211..=215 => d.exercise_selection(step - 211, w, cx),
                                    216..=218 => d.exercise_performance(step - 216, w, cx),
                                    219..=225 => d.exercise_context(step - 219, w, cx),
                                    226..=228 => d.exercise_metro(step - 226, w, cx),
                                    229..=231 => d.exercise_camera_item(step - 229, w, cx),
                                    232..=234 => d.exercise_weather(step - 232, w, cx),
                                    235..=236 => d.exercise_filters(step - 235, w, cx),
                                    237..=241 => d.exercise_subscriptions(step - 237, w, cx),
                                    242..=247 => d.exercise_feeds(step - 242, w, cx),
                                    248..=254 => d.exercise_interaction(step-248,w,cx),
                                    255..=265 => d.exercise_project_home(step-255,w,cx),
                                    266..=270 => d.exercise_sources(step-266,w,cx),
                                    271..=279 => d.exercise_project_api(step-271,w,cx),
                                    280..=288 => d.exercise_usage(step-280,w,cx),
                                    289..=300 => d.exercise_archive(step-289,w,cx),
                                    301..=308 => d.exercise_thumbnails(step-301,w,cx),
                                    309..=311 => d.exercise_services(step-309,w,cx),
                                    312 => d.exercise_slide_tools(w,cx),
                                    313 => d.exercise_show_tags(w,cx),
                                    314 => {
                                        completed.store(true, Ordering::Release);
                                        d.handle(Quit, w, cx);
                                    }
                                    _ => unreachable!(),
                                }
                            });
                        true
                    })
                    .unwrap();
                if step == 314 {
                    break;
                }
                if advance {
                    desk.read_with(cx, |d, _| {
                        let pos = d.screen.position.as_ref().map(|v| v.1);
                        match step {
                            3 | 4 | 5 | 6 => assert_eq!(pos, Some(1)),
                            7 => assert_eq!(pos, Some(3)),
                            _ => {}
                        }
                    })
                    .unwrap();
                    step += 1;
                    advanced = Instant::now();
                }
            }
        })
        .detach();
    });
    assert!(
        done.load(Ordering::Acquire),
        "GPUI quit before completing the scenario"
    );
}
