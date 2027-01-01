use super::*;
use crate::json;
use chrono::TimeZone;
#[test]
fn dynamic_text_uses_take_snapshot_and_handles_non_ascii() {
    let mut project = Project::empty();
    let mut show = Show::new(
        "Talk",
        &[
            (
                "Intro",
                "{show_name} {slide_number}/{layout_slides} {meta_author} {slide_group_next} {time_minutes+1} {$host} {meta_error?TBD} {literal}",
            ),
            ("Closing", "Thank you"),
        ],
    );
    show.data["meta"]["author"] = json!("Mélanie");
    project.shows[0] = Arc::new(show);
    project.interchange_data = Some(Arc::new(
        json!({"manifest":{"variables":{"h":{"name":"Host","text":"李"}}}}),
    ));
    let source = Source::new(&project, 0, 0, true).unwrap();
    let now = Local.with_ymd_and_hms(2026, 5, 5, 12, 59, 0).unwrap();
    Arc::make_mut(&mut project.shows[0]).data["name"] = json!("New name");
    let resolved = source.resolve(0, now, None);
    assert_eq!(
        resolved.text,
        "Talk 1/2 Mélanie Closing 00 李 TBD {literal}"
    );
    assert!(project.shows[0].cues[0].text.starts_with("{show_name}"));
    assert!(Arc::ptr_eq(
        &source.resolve(1, now, None),
        &source.show.cues[1]
    ));
}
fn at_noon() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 5, 5, 12, 0, 0).unwrap()
}
fn evaluate(p: &Project, index: usize, text: &str) -> String {
    Source::new(p, 0, index, true)
        .unwrap()
        .resolver(index, at_noon(), None)
        .text(text)
}
#[test]
fn variables_allow_indexed_sets_history_and_bounded_recursion() {
    let mut p = Project::empty();
    p.interchange_data = Some(Arc::new(json!({"manifest":{"variables":{
        "a":{"name":"Team","type":"text_set","activeTextSet":1,"textSetKeys":["Name","Role"],"textSets":[{"Name":"李","Role":"Host"},{"Name":"Alex","Role":"Welcome"}]},
        "b":{"name":"Ticket","type":"random_number","number":8,"sets":[{"maxValue":125},{"maxValue":99999,"disabled":true}],"setName":"Blue","setLog":[{"name":"Blue","number":"004"}]},
        "c":{"name":"Header","text":"{$team__name} • {time_hours}"},
        "d":{"name":"cycle","text":"{$loop}"},"e":{"name":"loop","text":"{$cycle}"},
        "f":{"name":"Box#3","text":"literal"},"g":{"name":"Muted","enabled":false,"text":"hidden"}
    }}})));
    assert_eq!(
        evaluate(
            &p,
            0,
            "{$team__name} {$team__name#1} {variable_team__role#2} {$team__role#4|n/a}"
        ),
        "Alex 李 Welcome n/a"
    );
    assert_eq!(evaluate(&p, 0, "{$team}"), "李, Host\nAlex, Welcome");
    assert_eq!(
        evaluate(&p, 0, "{$ticket} {variable_set_ticket} {$ticket_history}"),
        "008 Blue Blue: 004"
    );
    assert_eq!(
        evaluate(&p, 0, "{$header} {$box#3} {$muted?blank} {$cycle}"),
        "Alex • 12 literal blank {$cycle}"
    );
    let nested = Arc::make_mut(p.interchange_data.as_mut().unwrap());
    nested["manifest"]["variables"]["e"]["text"] = json!("{$cycle}{$cycle}");
    assert!(evaluate(&p, 0, "{$loop}").len() < LIMIT);
}

#[test]
fn timer_parts_and_clocks_use_total_minutes_overflow_and_padded_values() {
    let mut p = Project::empty();
    p.interchange_data = Some(Arc::new(json!({"manifest":{"timers":{
        "t":{"name":"Walk In","type":"counter","start":3785,"end":0},
        "c":{"name":"Break","type":"clock","time":"12:02:03"},
        "n":{"name":"Late","type":"counter","start":10,"value":-8,"end":0,"overflow":true}
    }}})));
    assert_eq!(
        evaluate(
            &p,
            0,
            "{timer_walk_in} {timer_m_walk_in} {timer_s_walk_in} {timer_mp_walk_in} {timer_sp_walk_in} {timer_seconds_walk_in}"
        ),
        "01:03:05 63 5 63 05 3785"
    );
    assert_eq!(
        evaluate(
            &p,
            0,
            "{timer_break} {timer_late} {timer_seconds_late} {timer_mp_late}:{timer_sp_late} {timer_missing|--}"
        ),
        "02:03 -00:08 -8 00:08 --"
    );
    assert_eq!(clock::timer_field("s", 61, true), "-61");
    assert_eq!(clock::timer_field("mp", 61, true), "00");
}

#[test]
fn scripture_passages_support_numbered_translations_and_final_reference() {
    let mut p = Project::empty();
    let mut s = Show::new(
        "Test Book 1:1–2",
        &[
            ("Test Book 1:1", "Opening\nTest Book 1:1"),
            ("Test Book 1:2", "Closing\nTest Book 1:2"),
        ],
    );
    s.data["origin"] = json!("scripture");
    s.data["meta"]["version"] = json!("Test Edition");
    s.data["slideDynamicValues"] =
        json!([{"scripture2_text":"Prueba","scripture2_name":"Español"}]);
    p.shows[0] = Arc::new(s);
    assert_eq!(
        evaluate(
            &p,
            0,
            "{scripture_book} {scripture_chapter}:{scripture_verses} {scripture_name} {scripture1_text} • {scripture2_text} {scripture2_name}"
        ),
        "Test Book 1:1 Test Edition Opening • Prueba Español"
    );
    assert_eq!(
        evaluate(
            &p,
            0,
            "{scripture_reference_last|pending} {scripture_reference_full}"
        ),
        "pending Test Book 1:1–2"
    );
    assert_eq!(
        evaluate(&p, 1, "{scripture_text} • {scripture_reference_last}"),
        "Closing • Test Book 1:1–2"
    );
    assert_eq!(
        evaluate(&p, 1, "{scripture2_text} {scripture_number}"),
        " 2"
    );
}

#[test]
fn project_offsets_include_sections_and_skip_disabled_slides() {
    let mut p = Project::empty();
    let mut s = Show::new(
        "First",
        &[("Start", "Intro"), ("Hidden", "Skip"), ("End", "Final")],
    );
    let id = s.cues[2].id.clone();
    s.data["slides"][&id]["notes"] = json!("Finish");
    s.data["slides"][&id]["items"]
        .as_array_mut()
        .unwrap()
        .push(crate::show::make_item("Part 2"));
    s.order()[1]["disabled"] = json!(true);
    s.compile().unwrap();
    p.shows[0] = Arc::new(s);
    p.shows.push(Arc::new(Show::new("Second", &[])));
    p.shows.push(Arc::new(Show::new("Third", &[])));
    p.set_section(0, Some("Welcome")).unwrap();
    p.set_section(2, Some("Lunch")).unwrap();
    let store = Arc::make_mut(p.interchange_data.as_mut().unwrap());
    store["entries"][&p.shows[0].key]["before"][0]["notes"] = json!("Open doors");
    store["entries"][&p.shows[2].key]["before"][0]["data"] = json!({"time":"12:04"});
    let src = Source::new(&p, 0, 0, true).unwrap();
    let mut r = src.resolver(0, at_noon(), None);
    r.context = Some(Arc::new(fields::ProjectInfo::new(&p, 0)));
    assert_eq!(r.text("{project_item_number}/{project_items_count} {project_section} {project_section_notes} {project_section+1} {project_section_time_until_next} {show_name+2}"),"2/5 Welcome Open doors Lunch 04:00 Third");
    assert_eq!(r.text("{slide_group_next} {slide_group_upcoming} {slide_notes+1} {slide_text+1#2} {slide_text+1#5|gone}"),"End End Finish Part 2 gone");
    assert_eq!(r.text("{slide_text+1}"), "Final\n\nPart 2");
}

#[test]
fn snapshots_replace_dynamic_data_without_following_input_urls() {
    let mut p = Project::empty();
    let mut s = Show::new(
        "Quiz",
        &[(
            "One",
            "{interaction_question} {interaction_input_options#2}",
        )],
    );
    s.data["dynamicValues"] = json!({"interaction_question":"Choose","interaction_input_options":["A or B","A","B"],"rss_local":"Announcement"});
    s.data["media"]["img"] =
        json!({"exif":{"image":{"Make":"Type","Model":"One"},"exif":{"ISO":800}}});
    s.order()[0]["background"] = json!("img");
    p.shows[0] = Arc::new(s);
    let src = Source::new(&p, 0, 0, true).unwrap();
    let resolved = src.resolve(0, at_noon(), None);
    assert_eq!(resolved.text, "Choose B");
    assert_eq!(
        evaluate(
            &p,
            0,
            "{rss_local} {txt_unavailable?offline} {exif_device} {exif_iso} {strange}"
        ),
        "Announcement offline Type One 800 {strange}"
    );
}

#[test]
fn freeshow_custom_scripture_pairs_produce_native_text_and_keep_the_source() {
    let mut p = Project::empty();
    let mut s = Show::new(
        "Combined",
        &[(
            "Item",
            "{scripture1_text} / {scripture2_text} ({scripture_reference})",
        )],
    );
    let id = s.cues[0].id.clone();
    s.data["slides"][&id]["customDynamicValues"] = json!({
        "scripture_text":[["1","<span>One</span>"],["2","Two<br>"],["0","Three"]],
        "scripture2_text":[["0","Eine &amp; zwei"]],
        "scripture_reference":"Sample 1:1–3"
    });
    p.shows[0] = Arc::new(s);
    let source = Source::new(&p, 0, 0, true).unwrap();
    let resolved = source.resolve(0, at_noon(), None);
    assert_eq!(
        resolved.text,
        "1 One 2 Two\nThree / Eine & zwei (Sample 1:1–3)"
    );
    assert!(p.shows[0].cues[0].text.contains("{scripture1_text}"));
}

impl Desk {
    pub(crate) fn dynamic_check(&mut self) {
        assert!(crate::operator::DATA.get().is_some());
        let saved = self.screen.clone();
        let (id, name) = self.planner.timer_choices().next().expect("Default timer");
        let (seconds, over) = self.planner.dynamic_timer(id).unwrap();
        let token = format!("{{timer_seconds_{}}}", normalized(name));
        let expected = clock::timer_field("seconds", seconds, over);
        let source = self.screen.dynamic.as_deref().unwrap();
        assert_eq!(self.dynamic_text("{show_name}"), source.show.name());
        assert_eq!(self.dynamic_text(&token), expected);
        self.screen.clear_overlays(true);
        let n = self.selection.project.overlays.len();
        self.selection
            .project
            .overlays
            .push(crate::overlays::Card::message(&format!("{{slide_number}} · {token}")).unwrap());
        self.toggle_overlay(n).unwrap();
        self.refresh_dynamic_overlays();
        assert_eq!(
            self.screen.overlay,
            format!(
                "{} · {expected}",
                self.screen.position.as_ref().unwrap().1 + 1
            )
        );
        self.screen.dynamic = None;
        self.refresh_dynamic_overlays();
        assert_eq!(self.screen.overlay, format!(" · {expected}"));
        assert_eq!(self.dynamic_text("{show_name|blank}"), "blank");
        assert_eq!(self.stage_dynamic_text("{active_project_name|clear} {project_section_notes|clear} {project_item_number|clear}", "Test"), "clear clear clear");
        self.selection.project.overlays.pop();
        self.screen = saved;
    }
}

fn large_grid() -> Project {
    let mut p = Project::empty();
    let mut show = Show::new(
        "Team",
        &[(
            "Intro",
            "{project_item_number}/{project_items_count} {slide_number} {$station_127} {show_name_next}",
        )],
    );
    let order = show.order();
    *order = vec![order[0].clone(); 24];
    show.compile().unwrap();
    p.shows[0] = Arc::new(show);
    for i in 1..250 {
        let mut other = Show::new(&format!("Room {i}"), &[("Welcome", "Welcome")]);
        other.key = format!("room-{i}");
        p.shows.push(Arc::new(other));
    }
    let mut variables = json!({});
    for n in 0..128 {
        variables[format!("key{n:03}")] =
            json!({"type":"text","name":format!("Station {n}"),"text":format!("Desk {n}")});
    }
    variables["zz"] = json!({"name":"station_127","text":"Duplicate"});
    p.interchange_data = Some(Arc::new(json!({"manifest":{"variables":variables}})));
    p
}
#[test]
fn visible_grid_shares_context_only_for_this_project_and_draw() {
    let mut p = large_grid();
    let mut grid = Grid::new(&p, 0);
    let a = Source::prepare(&mut grid, 0, false).unwrap();
    let b = Source::prepare(&mut grid, 23, false).unwrap();
    assert!(Arc::ptr_eq(
        a.context.as_ref().unwrap(),
        b.context.as_ref().unwrap()
    ));
    assert!(Arc::ptr_eq(&a.lookup, &b.lookup));
    assert_eq!(
        grid.resolve(23, None).unwrap().text,
        "1/250 24 Desk 127 Room 1"
    );
    assert_eq!(
        grid.resolve(0, None).unwrap().text,
        "1/250 1 Desk 127 Room 1"
    );
    Arc::make_mut(p.interchange_data.as_mut().unwrap())["manifest"]["variables"]["key127"]["text"] =
        json!("Updated");
    Arc::make_mut(&mut p.shows[1]).data["name"] = json!("Changed");
    assert_eq!(
        Grid::new(&p, 0).resolve(0, None).unwrap().text,
        "1/250 1 Updated Changed"
    );
    assert_eq!(
        a.resolve(0, at_noon(), None).text,
        "1/250 1 Desk 127 Room 1"
    );
    let mut plain = Grid::new(&p, 1);
    assert!(plain.resolve(0, None).is_none() && plain.now.is_none() && plain.lookup.is_none());
}
#[test]
#[ignore = "comparative timing for dynamic project and variable resolution"]
fn grid_benchmark() {
    use std::{hint::black_box, time::Instant};
    let p = large_grid();
    let draw = |reuse: bool| {
        let mut grid = Grid::new(&p, 0);
        (0..24)
            .map(|n| {
                let cue = if reuse {
                    grid.resolve(n, None).unwrap()
                } else {
                    let source = Source::new(&p, 0, n, false).unwrap();
                    source.lookup.set(None).unwrap(); // force the original name scan
                    source.resolve(n, Local::now(), None)
                };
                black_box(cue.text.clone())
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(draw(false), draw(true));
    let mut samples = [vec![], vec![]];
    for round in 0..31 {
        for mode in [round % 2, 1 - round % 2] {
            let now = Instant::now();
            black_box(draw(mode == 1));
            samples[mode].push(now.elapsed().as_micros());
        }
    }
    for group in &mut samples {
        group.sort_unstable();
    }
    eprintln!(
        "Dynamic grid benchmark, 250 shows, 128 named variables, 24 thumbnails, median of 31. Independent {} us, shared {} us",
        samples[0][15], samples[1][15]
    );
}

#[test]
fn section_fields_follow_the_clock_and_include_headings_after_the_last_show() {
    let mut p = Project::empty();
    let text =
        "{project_section} {project_section_time} {project_section_notes} {project_section+1|end}";
    p.shows = vec![Arc::new(Show::new("Program", &[("Stage", text)]))];
    p.interchange_data = Some(Arc::new(json!({
        "entries": { (p.shows[0].key.clone()): { "before": [
            {"type":"section", "name":"Arrival", "notes":"Doors", "data":{"time":"09:45"}},
            {"type":"section", "name":"Talk", "notes":"Welcome", "data":{"time":"12:00:05"}}
        ]}},
        "after": [
            {"type":"section", "name":"Duplicate", "notes":"Other", "data":{"time":"12:00:05"}},
            {"type":"section", "name":"Close", "notes":"Dismiss", "data":{"time":"12:05"}}
        ]
    })));
    let source = Source::new(&p, 0, 0, true).unwrap();
    assert!(source.ticking);
    let at = |seconds| at_noon() + chrono::Duration::seconds(seconds);
    assert_eq!(
        source.resolve(0, at(-10_000), None).text,
        "Arrival 09:45 Doors Talk"
    );
    assert_eq!(
        source.resolve(0, at(0), None).text,
        "Arrival 09:45 Doors Talk"
    );
    assert_eq!(
        source
            .resolver(0, at(0), None)
            .text("{project_section_time_until_next}"),
        "00:05"
    );
    assert_eq!(
        source.resolve(0, at(5), None).text,
        "Talk 12:00:05 Welcome Duplicate"
    );
    assert_eq!(
        source.resolve(0, at(315), None).text,
        "Close 12:05 Dismiss end"
    );
    assert_eq!(
        source
            .resolver(0, at(315), None)
            .text("{project_section-2} {project_item_number}/{project_items_count}"),
        "Talk 3/5"
    );
    assert_eq!(p.shows[0].cues[0].text, text);
}

#[test]
fn plain_take_freezes_project_for_later_stage_labels_and_preserves_opaque_row_offsets() {
    let mut p = Project::empty();
    p.shows = vec![
        Arc::new(Show::new("One", &[("First", "No fields")])),
        Arc::new(Show::new("Two", &[("Second", "No fields")])),
    ];
    p.interchange_data = Some(Arc::new(json!({
        "entries": { (p.shows[1].key.clone()): { "before": [
            {"type":"audio", "name":"Private path"},
            {"type":"section","name":"Morning"},
            {"type":"section","name":"Afternoon","data":{"time":"invalid"}}
        ]}}
    })));
    let first = Source::new(&p, 0, 0, true).unwrap();
    let second = Source::new(&p, 1, 0, true).unwrap();
    Arc::make_mut(&mut p.shows[1]).data["name"] = json!("Rehearsal");
    p.interchange_data = None;
    let fields = "{project_section} {show_name_next|gap} {show_name+2} {project_item_number}/{project_items_count}";
    assert_eq!(
        first.resolver(0, at_noon(), None).text(fields),
        "Morning gap Two 1/5"
    );
    assert_eq!(
        second
            .resolver(0, at_noon(), None)
            .text("{project_section} {show_name-2}"),
        "Afternoon One"
    );
    assert_eq!(evaluate(&p, 0, fields), " Rehearsal  1/2");
}

#[test]
fn time_fields_use_calendar_rollover_and_multi_day_countdowns() {
    let end = Local.with_ymd_and_hms(2026, 1, 31, 23, 59, 59).unwrap();
    let p = Project::empty();
    let source = Source::new(&p, 0, 0, true).unwrap();
    let mut r = source.resolver(0, end, None);
    assert_eq!(
        r.text("{time_date+1} {time_month+1} {time_month-1} {time_year+1}"),
        "01 03 12 2027"
    );
    assert_eq!(
        r.text("{time_hours+1}:{time_minutes+1}:{time_seconds+1}"),
        "00:00:00"
    );
    assert_eq!(clock::timer_field("", 90_003, false), "1, 01:00:03");
    assert_eq!(clock::timer_field("", -172_803, true), "-2, 00:03");
    assert_eq!(clock::timer_field("seconds", 90_003, false), "90003");
}

#[test]
fn literal_numeric_name_endings_win_before_offsets_and_indexes() {
    let mut p = Project::empty();
    let mut s = Show::new("Labels", &[("Footer", "Footer")]);
    s.data["meta"] = json!({"Channel-2":"Second","Channel":"First","Room#4":"Fourth"});
    s.data["dynamicValues"] =
        json!({"txt_desk-2":["One and Two", "One", "Two"], "rss_headline#3":"News"});
    p.shows[0] = Arc::new(s);
    p.interchange_data = Some(Arc::new(json!({"manifest":{
        "variables":{
            "v#6":{"name":"Guest-2", "text":"Sam"},
            "x":{"name":"Team","type":"text_set","textSetKeys":["Route-2","Room#4"],"textSets":[{"Route-2":"A","Room#4":"North"},{"Route-2":"B","Room#4":"South"}]},
            "h":{"name":"Hidden#2","enabled":false,"type":"random_number","setName":"Blue","setLog":[{"number":"004"}]}
        },
        "timers":{"a":{"type":"counter","name":"Break","start":2},"b":{"type":"counter","name":"Break-2","start":67},"c":{"type":"counter","name":"Break#3","start":5}}
    }})));
    assert_eq!(
        evaluate(
            &p,
            0,
            "{meta_channel-2} {meta_room#4} {timer_break-2} {timer_mp_break-2} {timer_seconds_break#3}"
        ),
        "Second Fourth 01:07 01 5"
    );
    assert_eq!(
        evaluate(
            &p,
            0,
            "{$guest-2} {#var:v#6|guest} {$team__route-2#2} {$team__room#4} {variable_team__room#4#2}"
        ),
        "Sam Sam B North South"
    );
    assert_eq!(
        evaluate(
            &p,
            0,
            "{txt_desk-2#2} {rss_headline#3} {variable_set_hidden#2|missing} {$hidden#2_history|empty}"
        ),
        "Two News missing empty"
    );
}
