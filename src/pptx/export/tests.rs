use super::super::{convert, package::Package};
use super::{Show, write};
use crate::show::make_item;
use serde_json::json;
use std::{io::Write, path::Path};

fn sample(folder: &Path) -> Show {
    let mut show = Show::new(
        "Test deck",
        &[
            ("Opening & welcome", ""),
            ("Disabled", "PRIVATE-DISABLED"),
            ("Gathering", ""),
        ],
    );
    let first = show.cues[0].clone();
    let source = folder.join("PRIVATE-image-original.png");
    image::RgbImage::from_fn(320, 180, |x, y| {
        image::Rgb([(10 + x / 10) as u8, (12 + y / 10) as u8, 52])
    })
    .save(&source)
    .unwrap();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&source)
        .unwrap()
        .write_all(b"PRIVATE-metadata")
        .unwrap();
    show.set_image(&first, Some(&source));
    let slide = &mut show.data["slides"][&first.id];
    slide["notes"] = json!("PRIVATE-notes");
    slide["items"][0] = json!({
        "style":"left:160px;top:230px;width:1600px;height:560px;",
        "align":"align-items:center;text-align:center;",
        "lines":[
            {"align":"text-align:center;","text":[
                {"value":"Hello & ","style":"color:#ffffff;font-size:110px;font-weight:bold;font-family:Arial;"},
                {"value":"welcome","style":"color:#ffcf51;font-size:95px;font-style:italic;text-decoration:underline;"}
            ]},
            {"align":"text-align:center;","text":[{"value":"Aujourd’hui  •  ようこそ","style":"font-size:58px;color:#ddeeff;"}]}
        ]
    });
    let last = show.cues[2].id.clone();
    show.data["slides"][&last]["items"] = json!([
        {"type":"text","gpuiShape":"Star","style":"left:180px;top:125px;width:155px;height:155px;background-color:#ffcf51;","lines":[]},
        {"type":"text","style":"left:380px;top:118px;width:920px;height:180px;","align":"text-align:left;align-items:center;","lines":[{"text":[{"value":"Gathering","style":"font-size:89px;font-weight:bold;color:#ffffff;"}]}]},
        {"type":"table","style":"left:170px;top:395px;width:1060px;height:435px;font-size:52px;color:#ffffff;","align":"text-align:left;align-items:center;",
        "table":{"colWidths":[2,1],"rowHeights":[1,1,1],"headers":true,"borderWidth":2,"borderColor":"#8996bb",
        "rows":[{"cells":[{"text":"Room"},{"text":"Seats"}]},{"cells":[{"text":"East"},{"text":"32"}]},{"cells":[{"text":"West"},{"text":"24"}]}]}},
        {"type":"qr_code","style":"left:1330px;top:395px;width:435px;height:435px;","qr_code":{"text":"Example gathering"}}
    ]);
    show.order()[1]["disabled"] = json!(true);
    let repeat = show.order()[0].clone();
    show.order().push(repeat);
    show.compile().unwrap();
    show
}

#[test]
fn interoperability_fixture() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("Synthetic.pptx");
    let show = sample(dir.path());
    let status = write(&show, &dest).unwrap();
    assert_eq!(status, "Exported 3 PowerPoint slides");
    let package = futures::executor::block_on(Package::open(&dest)).unwrap();
    for (path, data) in &package.parts {
        assert!(!String::from_utf8_lossy(data).contains("PRIVATE"), "{path}");
        if path.ends_with(".rels") || path.ends_with(".xml") {
            package.xml(path).unwrap();
            let xml = std::str::from_utf8(data).unwrap();
            assert!(!xml.contains("TargetMode="));
            assert!(!xml.contains(dir.path().to_str().unwrap()));
            assert!(!xml.contains("notesSlide"));
        }
    }
    // One shared photo for the entire presentation, plus one QR raster.
    assert_eq!(
        package
            .parts
            .keys()
            .filter(|k| k.starts_with("ppt/media/"))
            .count(),
        2
    );
    let restored = convert(&dest, &dir.path().join("restored")).unwrap();
    assert_eq!(restored.cues.len(), 3);
    assert_eq!(restored.cues[0].group, "Opening & welcome");
    assert_eq!(
        restored.cues[0].text,
        "Hello & welcome\nAujourd’hui  •  ようこそ"
    );
    assert_eq!(restored.cues[2].text, restored.cues[0].text);
    assert!(
        restored
            .cues
            .iter()
            .all(|c| c.notes.is_empty() && !c.disabled)
    );
    let layer = &restored.cues[0].layers[1];
    assert_eq!(layer.bounds, [160., 230., 1600., 560.]);
    assert!(layer.editable && layer.bold);
    assert_eq!(layer.size, 110.);
    let lines = &restored.data["slides"][&restored.cues[0].id]["items"][1]["lines"];
    let style = lines[0]["text"][1]["style"].as_str().unwrap();
    for attribute in [
        "font-style:italic",
        "underline",
        "font-size:95.00px",
        "color:#ffcf51",
    ] {
        assert!(style.contains(attribute), "{style}");
    }
    let items = &restored.data["slides"][&restored.cues[1].id]["items"];
    assert_eq!(items[1]["gpuiShape"], "Star");
    assert_eq!(items[3]["table"]["rows"][2]["cells"][1]["text"], "24");
    assert_eq!(items[3]["table"]["headers"], true);
    assert_eq!(items[4]["type"], "media");
    // Optional artifact for a separate reader/renderer in an isolated test run.
    if let Some(path) = std::env::var_os("FREESHOW_PPTX_FIXTURE") {
        let mut out = std::fs::File::create_new(path).unwrap();
        std::io::copy(&mut std::fs::File::open(&dest).unwrap(), &mut out).unwrap();
    }
}

#[test]
fn child_visibility_and_linked_repetitions_follow_active_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Steps.pptx");
    let mut s = Show::new("Order", &[("A", "Alpha"), ("B", "Bravo"), ("C", "Child")]);
    let parent = s.cues[0].id.clone();
    let child = s.cues[2].id.clone();
    s.data["slides"][&parent]["children"] = json!([child]);
    let a = s.order()[0].clone();
    let b = s.order()[1].clone();
    *s.order() = vec![b, a.clone(), a];
    s.order()[2]["children"][&child]["disabled"] = json!(true);
    s.compile().unwrap();
    write(&s, &path).unwrap();
    let back = convert(&path, &dir.path().join("again")).unwrap();
    let order = back
        .cues
        .iter()
        .map(|c| c.text.as_str())
        .collect::<Vec<_>>();
    assert_eq!(order, ["Bravo", "Alpha", "Child", "Alpha"]);
}

#[test]
fn unsupported_items_warn_and_hidden_content_is_absent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Safe.pptx");
    let mut s = Show::new("Safety", &[("A", "Use < and > 'with' & \"care\"\u{1}")]);
    let mut hidden = make_item("HIDDEN");
    hidden["style"] = json!("visibility:hidden;");
    let data = &mut s.data["slides"][&s.cues[0].id]["items"];
    data.as_array_mut().unwrap().extend([
        hidden,
        json!({"type":"clock","clock":{"type":"analog"}}),
        json!({"type":"media","src":dir.path().join("MISSING.png"),"style":"left:30px;"}),
    ]);
    s.compile().unwrap();
    let message = write(&s, &path).unwrap();
    assert!(
        message.contains("omitted") && message.contains("unavailable pictures"),
        "{message}"
    );
    let restored = convert(&path, &dir.path().join("again")).unwrap();
    assert_eq!(restored.cues[0].text, "Use < and > 'with' & \"care\"�");
    let p = futures::executor::block_on(Package::open(&path)).unwrap();
    assert!(
        !std::str::from_utf8(&p.parts["ppt/slides/slide1.xml"])
            .unwrap()
            .contains("MISSING")
    );
}

#[test]
fn failures_before_and_during_writing_leave_existing_file_intact() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Keep.pptx");
    std::fs::write(&path, b"previous document").unwrap();
    let mut s = Show::new("Empty", &[("X", "Text")]);
    s.order()[0]["disabled"] = json!(true);
    s.compile().unwrap();
    assert!(write(&s, &path).is_err());
    s.order()[0]["disabled"] = json!(false);
    s.compile().unwrap();
    s.cues.resize(1001, s.cues[0].clone());
    assert!(write(&s, &path).is_err());
    let mut s = Show::new("Large", &[("X", "Original")]);
    s.data["slides"][&s.cues[0].id]["items"][0]["lines"][0]["text"][0]["value"] =
        json!("&".repeat(900_000));
    assert!(write(&s, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"previous document");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn native_shape_geometry_gradient_and_line_use_drawingml() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Gradient.pptx");
    let mut show = Show::new("Shapes", &[("A", "")]);
    let item = &mut show.data["slides"][&show.cues[0].id]["items"][0];
    item["gpuiShape"] = json!("Arrow");
    item["style"] = json!(
        "top:15px;left:23px;width:220px;height:98px;background:linear-gradient(120deg,#3445aa 0%,#ffcc00 100%);border:4px solid #ff0000;opacity:0.5;"
    );
    show.compile().unwrap();
    write(&show, &path).unwrap();
    let package = futures::executor::block_on(Package::open(&path)).unwrap();
    let slide = package.xml("ppt/slides/slide1.xml").unwrap();
    let attr = |name: &str, key: &str| {
        slide
            .descendants()
            .find(|n| n.has_tag_name(name))
            .unwrap()
            .attribute(key)
            .unwrap()
            .to_owned()
    };
    assert_eq!(attr("prstGeom", "prst"), "rightArrow");
    assert_eq!(attr("lin", "ang"), "1800000");
    assert_eq!(attr("alpha", "val"), "50000");
    assert_eq!(attr("ln", "w"), "25400");
}

#[test]
fn content_types_relationships_and_slide_objects_are_self_contained() {
    use async_zip::base::read::seek::ZipFileReader;
    use futures::io::{AllowStdIo, AsyncReadExt, BufReader};
    use std::collections::{HashMap, HashSet};
    let folder = tempfile::tempdir().unwrap();
    let dest = folder.path().join("Graph.pptx");
    write(&sample(folder.path()), &dest).unwrap();
    let parts = futures::executor::block_on(async {
        let mut all = HashMap::new();
        let file = std::fs::File::open(&dest).unwrap();
        let mut zip = ZipFileReader::new(BufReader::new(AllowStdIo::new(file)))
            .await
            .unwrap();
        for i in 0..zip.file().entries().len() {
            let name = zip.file().entries()[i]
                .filename()
                .as_str()
                .unwrap()
                .to_string();
            let mut reader = zip.reader_without_entry(i).await.unwrap();
            let mut bytes = vec![];
            reader.read_to_end(&mut bytes).await.unwrap();
            assert!(all.insert(name, bytes).is_none());
        }
        all
    });
    let docs = parts
        .iter()
        .filter(|(k, _)| k.ends_with(".rels") || k.ends_with(".xml"))
        .map(|(k, v)| {
            (
                k.as_str(),
                roxmltree::Document::parse(std::str::from_utf8(v).unwrap()).unwrap(),
            )
        })
        .collect::<HashMap<_, _>>();
    let types = &docs["[Content_Types].xml"];
    let mut override_names = HashSet::new();
    for node in types.descendants().filter(|n| n.has_tag_name("Override")) {
        let name = node.attribute("PartName").unwrap().trim_start_matches('/');
        assert!(parts.contains_key(name), "{name}");
        assert!(override_names.insert(name));
    }
    assert!(override_names.contains("ppt/presentation.xml"));
    let mut visited = HashSet::new();
    let mut queue = vec![String::new()];
    while let Some(owner) = queue.pop() {
        if !visited.insert(owner.clone()) {
            continue;
        }
        if !owner.is_empty() && !owner.ends_with(".xml") {
            continue;
        }
        let (dir, name) = owner
            .rsplit_once('/')
            .map_or(("".to_string(), ""), |(dir, name)| {
                (format!("{dir}/"), name)
            });
        let rels = format!("{dir}_rels/{name}.rels");
        let mut ids = HashSet::new();
        if let Some(doc) = docs.get(rels.as_str()) {
            for rel in doc.descendants().filter(|n| n.has_tag_name("Relationship")) {
                assert!(ids.insert(rel.attribute("Id").unwrap()));
                assert!(rel.attribute("TargetMode").is_none());
                let target = rel.attribute("Target").unwrap();
                let mut path = std::path::PathBuf::from(&dir);
                for part in target.split('/') {
                    match part {
                        ".." => assert!(path.pop()),
                        "." | "" => panic!("invalid target"),
                        _ => path.push(part),
                    }
                }
                let member = path.to_str().unwrap().replace('\\', "/");
                assert!(parts.contains_key(&member), "{member}");
                queue.push(member);
            }
        }
        if owner.is_empty() {
            continue;
        }
        assert!(override_names.contains(owner.as_str()));
        let mut objects = HashSet::new();
        for node in docs[owner.as_str()]
            .descendants()
            .filter(|n| n.is_element())
        {
            if node.has_tag_name("cNvPr") {
                assert!(objects.insert(node.attribute("id").unwrap()));
            }
            for a in node.attributes().filter(|attr| {
                attr.namespace()
                    .is_some_and(|n| n.ends_with("/relationships"))
            }) {
                assert!(ids.contains(a.value()), "missing {} in {owner}", a.value());
            }
        }
    }
    assert!(
        parts
            .keys()
            .filter(|k| *k != "[Content_Types].xml" && !k.ends_with(".rels"))
            .all(|k| visited.contains(k))
    );
}

#[test]
fn centre_crop_and_contain_export_distinct_picture_placements() {
    let folder = tempfile::tempdir().unwrap();
    let src = folder.path().join("Wide.jpg");
    image::RgbImage::from_pixel(240, 120, image::Rgb([22u8, 100, 142]))
        .save(&src)
        .unwrap();
    let path = folder.path().join("Picture.pptx");
    let mut s = Show::new("Picture", &[("Image", "")]);
    s.data["slides"][&s.cues[0].id]["items"] = json!([
        {"type":"media","src":src,"style":"left:40px;top:0px;width:200px;height:200px;","fit":"cover"},
        {"type":"media","src":src,"style":"left:300px;top:0px;width:200px;height:200px;","fit":"contain"}
    ]);
    s.compile().unwrap();
    write(&s, &path).unwrap();
    let package = futures::executor::block_on(Package::open(&path)).unwrap();
    assert!(package.parts.contains_key("ppt/media/image1.jpg"));
    assert!(!package.parts.contains_key("ppt/media/image2.jpg"));
    let slide = package.xml("ppt/slides/slide1.xml").unwrap();
    let crop = slide
        .descendants()
        .find(|n| n.has_tag_name("srcRect"))
        .unwrap();
    assert_eq!(crop.attribute("l"), Some("25000"));
    assert_eq!(crop.attribute("r"), Some("25000"));
    let imported = convert(&path, &folder.path().join("again")).unwrap();
    assert_eq!(imported.cues[0].layers[0].bounds, [40., 0., 200., 200.]);
    assert_eq!(imported.cues[0].layers[1].bounds, [300., 50., 200., 100.]);
}

#[test]
fn manual_clip_and_zoom_export_the_visible_image_and_combine_with_fit() {
    let folder = tempfile::tempdir().unwrap();
    let src = folder.path().join("sample.png");
    image::RgbImage::from_pixel(320, 180, image::Rgb([40u8, 140, 20]))
        .save(&src)
        .unwrap();
    let path = folder.path().join("Crop.pptx");
    let mut show = Show::new("Crop", &[("First", "")]);
    show.data["slides"][&show.cues[0].id]["items"] = json!([
        {"type":"media","src":src,"fit":"fill","style":"left:120px;top:60px;width:320px;height:180px;",
            "cropping":{"type":"clip","left":25,"right":25,"bottom":50}},
        {"type":"media","src":src,"fit":"cover","style":"left:480px;top:180px;width:200px;height:120px;",
            "cropping":{"type":"ppt","left":25,"right":25}},
        {"type":"media","src":src,"fit":"fill","style":"width:500px;height:200px;",
            "cropping":{"type":"unsupported","left":25}}
    ]);
    show.compile().unwrap();
    assert!(
        write(&show, &path)
            .unwrap()
            .contains("invalid image crop omitted")
    );
    let package = futures::executor::block_on(Package::open(&path)).unwrap();
    let slide = package.xml("ppt/slides/slide1.xml").unwrap();
    let crops = slide
        .descendants()
        .filter(|n| n.has_tag_name("srcRect"))
        .collect::<Vec<_>>();
    assert_eq!(crops.len(), 2);
    assert_eq!(crops[0].attribute("l"), Some("25000"));
    assert_eq!(crops[0].attribute("b"), Some("50000"));
    assert_eq!(crops[1].attribute("l"), Some("25000"));
    assert_eq!(crops[1].attribute("t"), Some("23333"));
    let imported = convert(&path, &folder.path().join("again")).unwrap();
    assert_eq!(imported.cues[0].layers[0].bounds, [200., 60., 160., 90.]);
    assert_eq!(imported.cues[0].layers[1].bounds, [480., 180., 200., 120.]);
}
