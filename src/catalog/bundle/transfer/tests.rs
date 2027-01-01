use super::*;

fn project(names: &[&str]) -> Project {
    let mut p = Project::empty();
    p.shows = names
        .iter()
        .map(|name| {
            let mut show = Show::new(name, &[("Verse", name)]);
            show.key = name.to_string();
            Arc::new(show)
        })
        .collect();
    p.interchange_data = Some(Arc::new(json!({"manifest":{"project":{"id":"service"}}})));
    p
}
fn data(p: &mut Project) -> &mut V {
    Arc::make_mut(p.interchange_data.as_mut().unwrap())
}
fn exported(p: &Project) -> V {
    serde_json::from_slice(&p.interchange().unwrap()).unwrap()
}
fn order(p: &Project) -> Vec<&str> {
    p.shows.iter().map(|s| s.name()).collect()
}

#[test]
fn selected_order_keeps_entry_fields_and_fresh_keys_without_stealing_existing_ids() {
    let mut source = project(&["Shared", "B", "C"]);
    source.set_section(0, Some("Never cloned")).unwrap();
    data(&mut source)["entries"]["Shared"]["entry"] = json!({
        "id":"Shared","type":"show","played":true,"providerItemId":"opaque","scheduleLength":123
    });
    let song = Arc::make_mut(&mut source.shows[0]);
    let layout = song.layout().to_owned();
    song.data["layouts"]["short"] = song.data["layouts"][&layout].clone();
    song.data["settings"]["activeLayout"] = json!("short");
    song.data["extension"] = json!({"id":"Shared","private_notes":"keep"});
    song.compile().unwrap();
    let mut current = project(&["X", "Shared", "Z"]);
    current.set_section(1, Some("Opening")).unwrap();
    let before = exported(&current);
    let mixed = insert_project_shows(&current, &source, &[2, 0, 0], Some(1)).unwrap();
    assert_eq!(order(&mixed), ["X", "C", "Shared", "Shared", "Shared", "Z"]);
    assert_eq!(mixed.section(4), Some("Opening"));
    assert_eq!(mixed.section(2), None);
    assert!(Arc::ptr_eq(&mixed.shows[4], &current.shows[1]));
    assert_ne!(mixed.shows[2].key, "Shared");
    assert_ne!(mixed.shows[2].key, mixed.shows[3].key);
    assert_eq!(mixed.shows[2].layout(), "short");
    assert_eq!(mixed.shows[2].data["extension"]["id"], "Shared");
    let slot = &metadata(&mixed)["entries"][&mixed.shows[2].key];
    assert!(slot["entry"]["played"].is_null());
    assert_eq!(slot["entry"]["providerItemId"], "opaque");
    assert_eq!(slot["entry"]["scheduleLength"], 123);
    let output = exported(&mixed);
    let rows = &output["project"]["shows"];
    assert_eq!(rows[2]["id"], rows[3]["id"]);
    assert_ne!(rows[2]["id"], "Shared");
    assert_eq!(rows[5]["id"], "Shared");
    assert_eq!(exported(&current), before);
    let again = Project::from_data(output).unwrap();
    assert_eq!(order(&again), order(&mixed));
    assert_eq!(again.shows[2].layout(), "short");
    assert_eq!(again.section(4), Some("Opening"));
}

fn rich_project() -> Project {
    let mut p = project(&["Intro", "Song", "Unused"]);
    data(&mut p)["manifest"] = json!({
        "project":{"id":"source","notes":"secret"},
        "categories":{"x":{"name":"Songs"}},
        "templates":{"x":{"name":"Heading","items":[]}},
        "actions":{
            "x":{"name":"Group","triggers":["run_action:1"],"actionValues":{"run_action:1":{"id":"child"}}},
            "child":{"name":"Take","tags":["g"],"triggers":["change_variable","id_select_show","index_select_project_item"],
                "actionValues":{"change_variable":{"id":"x"},"id_select_show":{"id":"Song"},"index_select_project_item":{"index":1}}},
            "private":{"name":"Not used"}
        },
        "variables":{"x":{"type":"text","name":"Host","text":"{$title}"},"nested":{"name":"Title","text":"Guest"}},
        "effects":{"x":{"name":"Glow"}},
        "tags":{"action":{"g":{"name":"Live"}},"show":{"g":{"name":"Team"}},"media":{"g":{"name":"Music"}}},
        "media":{"missing.ogg":{"volume":0.4,"tags":["g"]}},
        "privateSettings":{"secret":"never copy"}
    });
    let mut assets = json!({"overlays":{"x":{"name":"Logo","items":[]}}});
    p.read_overlays(&mut assets).unwrap();
    let s = Arc::make_mut(&mut p.shows[0]);
    let slide = s.cues[0].id.clone();
    s.data["settings"]["template"] = json!("x");
    s.data["category"] = json!("x");
    s.data["quickAccess"] = json!({"tags":["g"]});
    s.data["slides"][&slide]["items"][0]["button"] = json!({"press":"x"});
    s.data["slides"][&slide]["items"][0]["lines"][0]["text"][0]["value"] =
        json!("x {#var:x} {$host}");
    s.data["media"]["x"] = json!({"type":"audio","path":"missing.ogg"});
    s.order()[0]["audio"] = json!(["x"]);
    s.order()[0]["overlays"] = json!(["x"]);
    s.order()[0]["effects"] = json!(["x"]);
    s.order()[0]["actions"] = json!({"slideActions":[{"id":"inline","triggers":["run_action"],"actionValues":{"run_action":{"id":"x"}}}]});
    s.compile().unwrap();
    p
}

#[test]
fn collisions_are_remapped_in_each_namespace_including_nested_action_targets() {
    let source = rich_project();
    let mut current = project(&["Original"]);
    let m = &mut data(&mut current)["manifest"];
    for table in ["categories", "templates", "variables", "effects"] {
        m[table]["x"] = json!({"name":"Existing"});
    }
    // Same action body, but its nested target is different in this project.
    m["actions"]["x"] = metadata(&source)["manifest"]["actions"]["x"].clone();
    m["actions"]["child"] = json!({"name":"Existing"});
    m["tags"]["show"]["g"] = json!({"name":"Existing"});
    current
        .read_overlays(&mut json!({"overlays":{"x":{"name":"Existing","items":[]}}}))
        .unwrap();
    let result = insert_project_shows(&current, &source, &[0, 1], None).unwrap();
    let doc = exported(&result);
    let show = &result.shows[1];
    let slide = &show.data["slides"][&show.cues[0].id];
    let first = show.options(&show.cues[0]);
    let key = string(&slide["items"][0]["button"]["press"]);
    assert_ne!(key, "x");
    assert_eq!(
        first["actions"]["slideActions"][0]["actionValues"]["run_action"]["id"],
        key
    );
    let child = string(&doc["actions"][key]["actionValues"]["run_action:1"]["id"]);
    assert_ne!(child, "child");
    let ops = &doc["actions"][child]["actionValues"];
    assert_eq!(ops["id_select_show"]["id"], result.shows[2].key);
    assert_eq!(ops["index_select_project_item"]["index"], 2);
    let var = string(&ops["change_variable"]["id"]);
    assert_ne!(var, "x");
    assert_eq!(doc["variables"][var]["name"], "Host");
    assert_eq!(doc["variables"]["nested"]["text"], "Guest");
    assert_eq!(
        show.cues[0].text.as_str(),
        format!("x {{#var:{var}}} {{$host}}")
    );
    assert_eq!(doc["actions"]["child"]["name"], "Existing");
    assert_eq!(doc["variables"]["x"]["name"], "Existing");
    assert_eq!(
        doc["categories"][string(&show.data["category"])]["name"],
        "Songs"
    );
    assert_eq!(
        doc["templates"][string(&show.data["settings"]["template"])]["name"],
        "Heading"
    );
    assert_eq!(doc["effects"][string(&first["effects"][0])]["name"], "Glow");
    assert_eq!(
        doc["overlays"][string(&first["overlays"][0])]["name"],
        "Logo"
    );
    assert_eq!(result.overlays.len(), 2);
    assert_eq!(
        doc["tags"]["show"][string(&show.data["quickAccess"]["tags"][0])]["name"],
        "Team"
    );
    assert_eq!(doc["tags"]["action"]["g"]["name"], "Live");
    assert_eq!(doc["tags"]["media"]["g"]["name"], "Music");
    assert_eq!(first["audio"][0], "x");
    assert_eq!(result.audio, [PathBuf::from("missing.ogg")]);
    assert!(doc["actions"]["private"].is_null() && doc["privateSettings"].is_null());
    assert_ne!(doc["project"]["notes"], "secret");
    let reopened = Project::from_data(doc.clone()).unwrap();
    assert_eq!(ops["id_select_show"]["id"], reopened.shows[2].key);
}

#[test]
fn missing_links_conflicting_variables_cycles_and_unavailable_rows_fail_atomically() {
    let mut dest = project(&["Only"]);
    let source = rich_project();
    assert!(insert_project_shows(&dest, &source, &[0], None).is_err());
    assert!(insert_project_shows(&dest, &source, &[0, 1, 1], None).is_err());
    let mut broken = source.clone();
    data(&mut broken)["manifest"]["effects"] = json!({});
    assert!(insert_project_shows(&dest, &broken, &[1, 0], None).is_err());
    let mut cyclic = source.clone();
    data(&mut cyclic)["manifest"]["actions"]["child"]["actionValues"]["run_action"] =
        json!({"id":"x"});
    assert!(insert_project_shows(&dest, &cyclic, &[0, 1], None).is_err());
    let mut unknown = source.clone();
    data(&mut unknown)["entries"]["Song"]["entry"] = json!({"type":"show_placeholder","id":"no"});
    assert!(insert_project_shows(&dest, &unknown, &[1], None).is_err());
    data(&mut dest)["manifest"]["variables"]["other"] = json!({"name":" HOST  ","text":"Other"});
    let prior = exported(&dest);
    assert!(insert_project_shows(&dest, &source, &[0, 1], None).is_err());
    assert_eq!(exported(&dest), prior);
    assert!(dest.audio.is_empty());
}

#[test]
fn standalone_overlay_and_media_entries_are_preserved_and_kept_local() {
    let src=Project::from_data(json!({
        "project":{"name":"Source","shows":[{"type":"overlay","id":"o","name":"Card"},{"type":"audio","id":"local.ogg","muted":true}]},
        "overlays":{"o":{"name":"Message","items":[]}}
    })).unwrap();
    let mut dst = project(&["Intro"]);
    dst.read_overlays(&mut json!({"overlays":{"o":{"name":"Original","items":[]}}}))
        .unwrap();
    let mixed = insert_project_shows(&dst, &src, &[1, 0], Some(0)).unwrap();
    let doc = exported(&mixed);
    let rows = &doc["project"]["shows"];
    assert_eq!(rows[0]["id"], "local.ogg");
    assert_eq!(rows[0]["muted"], true);
    assert_eq!(mixed.audio.len(), 1);
    assert_eq!(rows[1]["type"], "overlay");
    assert_ne!(rows[1]["id"], "o");
    assert_eq!(doc["overlays"][string(&rows[1]["id"])]["name"], "Message");
    let mut unsafe_source = src.clone();
    data(&mut unsafe_source)["entries"][&src.shows[1].key]["entry"]["id"] =
        json!("//server/share/track.ogg");
    assert!(insert_project_shows(&dst, &unsafe_source, &[1], None).is_err());
}

#[test]
fn insertion_limits_and_destination_locks_are_checked_before_copying() {
    let mut dst = project(&["One"]);
    let src = project(&["Second"]);
    for rows in [vec![], vec![1], vec![0; 20_000]] {
        assert!(insert_project_shows(&dst, &src, &rows, None).is_err());
    }
    assert!(insert_project_shows(&dst, &src, &[0], Some(2)).is_err());
    assert!(Budget(4).charge(&json!({"larger":true})).is_err());
    data(&mut dst)["manifest"]["project"]["locked"] = json!(true);
    assert!(insert_project_shows(&dst, &src, &[0], None).is_err());
    data(&mut dst)["manifest"]["project"]["locked"] = json!("false");
    assert!(insert_project_shows(&dst, &src, &[0], None).is_err());
    data(&mut dst)["manifest"]["project"] = json!([]);
    assert!(insert_project_shows(&dst, &src, &[0], None).is_err());
}

#[test]
fn library_batch_reads_only_the_requested_documents_and_preserves_result_order() {
    let temporary = tempfile::tempdir().unwrap();
    let mut book = Book::create(temporary.path(), "Batched").unwrap();
    let p = project(&["First", "Second", "Third"]);
    for item in &p.shows {
        book.store(None, item.as_ref().clone()).unwrap();
    }
    let mut dest = project(&["Original"]);
    let out = book.insert_shows(&dest, &[2, 0, 2], Some(0)).unwrap();
    assert_eq!(order(&out), ["Third", "First", "Third", "Original"]);
    assert_ne!(out.shows[0].key, out.shows[2].key);
    assert_eq!(out.shows[0].data, out.shows[2].data);
    assert!(book.insert_shows(&dest, &[0, 4], None).is_err());
    data(&mut dest)["manifest"]["project"]["locked"] = json!(true);
    assert!(book.insert_shows(&dest, &[1], None).is_err());
}

#[test]
fn split_variable_fields_survive_rich_text_styles_and_identifier_collisions() {
    let mut source = project(&["A"]);
    data(&mut source)["manifest"]["variables"] = json!({
        "a":{"name":"Alpha","text":"A"},
        "b":{"name":"Team name","text":"B"}
    });
    let song = Arc::make_mut(&mut source.shows[0]);
    let slide = song.cues[0].id.clone();
    song.data["slides"][&slide]["items"][0]["lines"][0]["text"] = json!([
        {"value":"Å {#v","style":"color:red;"},
        {"value":"ar:a} vs {$team_","style":"color:blue;"},
        {"value":"name} {#var:"},{"value":"a} ☆"}
    ]);
    song.compile().unwrap();
    let mut dst = project(&["B"]);
    data(&mut dst)["manifest"]["variables"]["a"] = json!({"name":"Existing","text":"C"});
    let result = insert_project_shows(&dst, &source, &[0], None).unwrap();
    let vars = &metadata(&result)["manifest"]["variables"];
    let new = vars
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, v)| v["name"] == "Alpha")
        .unwrap()
        .0;
    assert_ne!(new, "a");
    assert_eq!(vars["b"]["name"], "Team name");
    assert_eq!(
        result.shows[1].cues[0].text.as_str(),
        format!("Å {{#var:{new}}} vs {{$team_name}} {{#var:{new}}} ☆")
    );
    assert_eq!(
        result.shows[1].data["slides"][&slide]["items"][0]["lines"][0]["text"][1]["style"],
        "color:blue;"
    );
}
