use super::*;
use async_zip::{Compression, ZipEntryBuilder, base::write::ZipFileWriter};

fn fixture(order: &str, slide: &str) -> Vec<(&'static str, Vec<u8>)> {
    let deck = format!(
        r#"<p:presentation xmlns:p="urn:p" xmlns:r="urn:relationships"><p:sldIdLst>{order}</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#
    );
    let rels = r#"<Relationships><Relationship Id="a" Type="o/slide" Target="slides/slide1.xml"/><Relationship Id="b" Type="o/slide" Target="/ppt/slides/slide2.xml"/></Relationships>"#;
    vec![
        ("ppt/presentation.xml",deck.into_bytes()),
        ("ppt/_rels/presentation.xml.rels",rels.as_bytes().to_vec()),
        ("ppt/slides/slide1.xml",slide.as_bytes().to_vec()),
        ("ppt/slides/slide2.xml",br#"<sld show="0"><cSld name="Hidden"><spTree><sp><spPr><xfrm><off x="0" y="0"/><ext cx="635000" cy="635000"/></xfrm></spPr><txBody><p><r><t>Intro</t></r></p></txBody></sp></spTree></cSld></sld>"#.to_vec()),
    ]
}
fn write(path: &Path, members: Vec<(&str, Vec<u8>)>) {
    futures::executor::block_on(async {
        let mut zip = ZipFileWriter::new(Vec::new());
        for (name, bytes) in members {
            zip.write_entry_whole(
                ZipEntryBuilder::new(name.to_string().into(), Compression::Deflate),
                &bytes,
            )
            .await
            .unwrap();
        }
        std::fs::write(path, zip.close().await.unwrap()).unwrap();
    });
}
const ONE: &str = r#"<p:sldId id="300" r:id="a"/>"#;
#[test]
fn relationships_determine_order_theme_notes_and_editable_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Event.pptx");
    let order = format!(r#"<p:sldId id="301" r:id="b"/>{ONE}"#);
    let mut files = fixture(
        &order,
        r#"<p:sld xmlns:p="urn:p" xmlns:a="urn:drawing">
      <p:cSld name="Reading"><p:spTree><p:sp>
      <p:nvSpPr><p:nvPr><p:ph idx="3" type="title"/></p:nvPr></p:nvSpPr>
      <p:txBody><a:bodyPr lIns="0" tIns="0" bIns="0" rIns="0" anchor="ctr"/>
      <a:p><a:pPr algn="ctr"/><a:r><a:rPr sz="3600" b="1"><a:solidFill><a:schemeClr val="accent1"/></a:solidFill><a:latin typeface="Aptos"/></a:rPr><a:t>One &amp; </a:t></a:r>
      <a:r><a:rPr i="1" u="sng"/><a:t>Two</a:t></a:r><a:br/><a:r><a:t>Three</a:t></a:r></a:p>
      <a:p><a:pPr><a:buChar char="•"/></a:pPr><a:r><a:t>Next</a:t></a:r></a:p></p:txBody>
      </p:sp></p:spTree></p:cSld><p:transition/></p:sld>"#,
    );
    files.extend([
        ("ppt/slides/_rels/slide1.xml.rels",br#"<Relationships><Relationship Id="layout" Type="o/slideLayout" Target="../slideLayouts/layout.xml"/><Relationship Id="notes" Type="o/notesSlide" Target="../notesSlides/n.xml"/></Relationships>"#.to_vec()),
        ("ppt/slideLayouts/layout.xml",br#"<sldLayout><cSld><spTree><sp><nvSpPr><nvPr><ph idx="3" type="title"/></nvPr></nvSpPr><spPr><xfrm><off x="635000" y="1270000"/><ext cx="6350000" cy="1905000"/></xfrm></spPr><txBody><p><r><t>Click to edit</t></r></p></txBody></sp></spTree></cSld></sldLayout>"#.to_vec()),
        ("ppt/slideLayouts/_rels/layout.xml.rels",br#"<Relationships><Relationship Id="m" Type="o/slideMaster" Target="../slideMasters/master.xml"/></Relationships>"#.to_vec()),
        ("ppt/slideMasters/master.xml",br#"<sldMaster><cSld><bg><bgPr><solidFill><srgbClr val="152030"/></solidFill></bgPr></bg></cSld></sldMaster>"#.to_vec()),
        ("ppt/slideMasters/_rels/master.xml.rels",br#"<Relationships><Relationship Id="theme" Type="o/theme" Target="../theme/one.xml"/></Relationships>"#.to_vec()),
        ("ppt/theme/one.xml",br#"<theme><clrScheme><accent1><srgbClr val="62CCFF"/></accent1></clrScheme></theme>"#.to_vec()),
        ("ppt/notesSlides/n.xml",br#"<notes><sp><nvSpPr><nvPr><ph type="sldNum"/></nvPr></nvSpPr><txBody><p><r><t>99</t></r></p></txBody></sp><sp><nvSpPr><nvPr><ph type="body"/></nvPr></nvSpPr><txBody><p><r><t>Presenter only</t></r></p></txBody></sp></notes>"#.to_vec()),
    ]);
    write(&path, files);
    let s = convert(&path, &dir.path().join("imports")).unwrap();
    assert_eq!(s.name(), "Event");
    assert_eq!(s.cues.len(), 2);
    assert_eq!(s.cues[0].text, "Intro");
    assert!(s.cues[0].disabled);
    let cue = &s.cues[1];
    assert_eq!(cue.text, "One & Two\nThree\n• Next");
    assert_eq!(cue.group, "Reading");
    assert_eq!(cue.notes, "Presenter only");
    assert_eq!(cue.bg, "#152030");
    let l = &cue.layers[0];
    assert_eq!(l.bounds, [100., 200., 1000., 300.]);
    assert_eq!(l.size, 72.);
    assert_eq!(l.fg, 0x62ccff);
    assert_eq!(l.family.as_deref(), Some("Aptos"));
    assert!(l.bold);
    assert_eq!(l.align, "center");
    assert_eq!(l.vertical, "center");
    let item = &s.data["slides"][&cue.id]["items"][0];
    let second = item["lines"][0]["text"][1]["style"].as_str().unwrap();
    assert!(second.contains("italic") && second.contains("underline"));
    assert_eq!(
        s.data["gpuiPptx"]["unsupported"][0],
        "animations and transitions"
    );
    assert_eq!(
        Show::parse(std::str::from_utf8(&s.export().unwrap()).unwrap())
            .unwrap()
            .data,
        s.data
    );
}
#[test]
fn grouped_shapes_cropped_media_and_external_picture_are_safe() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Image.ppsx");
    let imports = dir.path().join("imports");
    let mut files = fixture(
        ONE,
        r#"<sld xmlns:r="urn:relationships"><cSld><spTree>
    <grpSp><grpSpPr><xfrm><off x="635000" y="1270000"/><ext cx="2540000" cy="1270000"/><chOff x="10" y="20"/><chExt cx="400" cy="200"/></xfrm></grpSpPr>
    <sp><spPr><xfrm><off x="10" y="20"/><ext cx="200" cy="200"/></xfrm><prstGeom prst="ellipse"/><solidFill><srgbClr val="FF5522"/></solidFill></spPr></sp>
    <pic><blipFill><blip r:embed="im"/><srcRect l="50000"/></blipFill><spPr><xfrm><off x="210" y="20"/><ext cx="200" cy="200"/></xfrm></spPr></pic>
    <pic><blipFill><blip r:embed="ex"/></blipFill><spPr><xfrm><off x="210" y="20"/><ext cx="200" cy="200"/></xfrm></spPr></pic>
    </grpSp></spTree></cSld></sld>"#,
    );
    let image = image::RgbaImage::from_fn(2, 1, |x, _| {
        image::Rgba(if x == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 255]
        })
    });
    let mut raw = std::io::Cursor::new(Vec::new());
    image.write_to(&mut raw, image::ImageFormat::Png).unwrap();
    files.push(("ppt/media/a b.png", raw.into_inner()));
    files.push(("ppt/slides/_rels/slide1.xml.rels",br#"<Relationships><Relationship Id="im" Type="o/image" Target="../media/a%20b.png"/><Relationship Id="ex" Type="o/image" TargetMode="External" Target="https://example.invalid/file.png"/></Relationships>"#.to_vec()));
    write(&path, files);
    let show = convert(&path, &imports).unwrap();
    let layers = &show.cues[0].layers;
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[0].bounds, [100., 200., 200., 200.]);
    assert_eq!(layers[1].bounds, [300., 200., 200., 200.]);
    let ellipse = image::open(layers[0].image.as_ref().unwrap())
        .unwrap()
        .into_rgba8();
    assert_eq!(ellipse.get_pixel(0, 0).0[3], 0);
    assert_eq!(ellipse.get_pixel(100, 100).0, [255, 85, 34, 255]);
    let file = layers[1].image.as_ref().unwrap();
    assert!(file.starts_with(&imports));
    assert_eq!(
        image::open(file).unwrap().into_rgba8().get_pixel(0, 0).0,
        [0, 255, 0, 255]
    );
    assert_eq!(
        show.data["gpuiPptx"]["unsupported"][0],
        "linked or unsupported pictures"
    );
}
#[test]
fn malformed_or_oversized_parts_abort_the_entire_import() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Invalid.pptx");
    let imports = dir.path().join("imports");
    let order = format!(r#"{ONE}<p:sldId id="99" r:id="missing"/>"#);
    let files = fixture(
        &order,
        r#"<sld><cSld><spTree><sp><spPr><solidFill><srgbClr val="AB1234"/></solidFill></spPr></sp></spTree></cSld></sld>"#,
    );
    write(&path, files);
    assert!(convert(&path, &imports).is_err());
    assert_eq!(std::fs::read_dir(&imports).unwrap().count(), 0);
    for extra in [
        ("../outside.png", vec![1]),
        ("ppt/oversized.xml", vec![32u8; 4 * 1024 * 1024 + 1]),
        ("ppt/presentation.xml", vec![]),
    ] {
        let mut files = fixture(ONE, "<sld/>");
        files.push(extra);
        write(&path, files);
        assert!(convert(&path, &imports).is_err());
    }
    assert!(!dir.path().join("outside.png").exists());
}
