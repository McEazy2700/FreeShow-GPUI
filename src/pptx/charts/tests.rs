use super::super::{convert, export, package::Package};
use crate::{Show, V, chart, json};
use async_zip::{
    Compression, ZipEntryBuilder,
    base::{read::seek::ZipFileReader, write::ZipFileWriter},
};
use futures::io::{AsyncReadExt, BufReader, Cursor};
use std::{collections::HashMap, path::Path};

fn pack(parts: Vec<(&str, Vec<u8>)>) -> Vec<u8> {
    futures::executor::block_on(async {
        let mut writer = ZipFileWriter::new(Vec::new());
        for (name, bytes) in parts {
            writer
                .write_entry_whole(
                    ZipEntryBuilder::new(name.to_string().into(), Compression::Deflate),
                    &bytes,
                )
                .await
                .unwrap();
        }
        writer.close().await.unwrap()
    })
}
fn unpack(bytes: &[u8]) -> HashMap<String, Vec<u8>> {
    futures::executor::block_on(async {
        let mut reader = ZipFileReader::new(BufReader::new(Cursor::new(bytes)))
            .await
            .unwrap();
        let mut parts = HashMap::new();
        for i in 0..reader.file().entries().len() {
            let name = reader.file().entries()[i]
                .filename()
                .as_str()
                .unwrap()
                .to_string();
            let mut data = Vec::new();
            reader
                .reader_without_entry(i)
                .await
                .unwrap()
                .read_to_end(&mut data)
                .await
                .unwrap();
            parts.insert(name, data);
        }
        parts
    })
}
fn fixture(folder: &Path, body: &str, link: &str, hidden: bool) -> anyhow::Result<Show> {
    let path = folder.join("Chart.pptx");
    let slide = format!(
        r#"<p:sld xmlns:p="p" xmlns:c="c" xmlns:a="a" xmlns:r="r"><p:cSld><p:spTree>
<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="2" name="Chart" hidden="{}"/></p:nvGraphicFramePr><p:xfrm>
<a:off x="635000" y="1270000"/><a:ext cx="6350000" cy="3175000"/></p:xfrm>
<a:graphic><a:graphicData><c:chart r:id="chart"/></a:graphicData></a:graphic></p:graphicFrame>
</p:spTree></p:cSld></p:sld>"#,
        u8::from(hidden)
    );
    let links = format!(
        r#"<Relationships><Relationship Id="chart" Type="o/chart" {link}/></Relationships>"#
    );
    let chart = format!(
        r#"<c:chartSpace xmlns:c="c" xmlns:a="a" xmlns:r="r"><c:chart>{body}</c:chart>
<c:externalData r:id="workbook"><c:autoUpdate val="1"/></c:externalData></c:chartSpace>"#
    );
    let bytes=pack(vec![
        ("ppt/presentation.xml",br#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst><p:sldId id="256" r:id="slide"/></p:sldIdLst></p:presentation>"#.to_vec()),
        ("ppt/_rels/presentation.xml.rels",br#"<Relationships><Relationship Id="slide" Type="o/slide" Target="slides/slide1.xml"/></Relationships>"#.to_vec()),
        ("ppt/slides/slide1.xml",slide.into_bytes()),
        ("ppt/slides/_rels/slide1.xml.rels",links.into_bytes()),
        ("ppt/charts/chart1.xml",chart.into_bytes()),
        ("ppt/charts/_rels/chart1.xml.rels",br#"<Relationships><Relationship Id="workbook" Type="o/package" TargetMode="External" Target="https://invalid.example/PRIVATE.xlsx"/></Relationships>"#.to_vec()),
        ("ppt/embeddings/PRIVATE.xlsx",b"not a spreadsheet".to_vec())
    ]);
    std::fs::write(&path, bytes)?;
    convert(&path, &folder.join("data"))
}
fn items(show: &Show, i: usize) -> &[V] {
    show.data["slides"][&show.cues[i].id]["items"]
        .as_array()
        .unwrap()
}
fn grid(v: &V) -> V {
    serde_json::from_str(v["chart"]["data"].as_str().unwrap()).unwrap()
}
const LOCAL: &str = r#"Target="../charts/chart1.xml""#;

#[test]
fn reads_cached_data_by_point_index_without_importing_formulas_or_workbooks() {
    let dir = tempfile::tempdir().unwrap();
    let body = r#"<c:plotArea><c:barChart><c:barDir val="col"/><c:ser>
<c:tx><c:strRef><c:f>[PRIVATE.xlsx]Data!$B$1</c:f><c:strCache><c:pt idx="0"><c:v>Year</c:v></c:pt></c:strCache></c:strRef></c:tx>
<c:spPr><a:solidFill><a:srgbClr val="00AA22"/></a:solidFill></c:spPr>
<c:dPt><c:idx val="1"/><c:spPr><a:solidFill><a:srgbClr val="122345"/></a:solidFill></c:spPr></c:dPt>
<c:cat><c:strRef><c:f>PRIVATE</c:f><c:strCache><c:ptCount val="2"/><c:pt idx="1"><c:v>B &amp; C</c:v></c:pt><c:pt idx="0"><c:v>{show_name}</c:v></c:pt></c:strCache></c:strRef></c:cat>
<c:val><c:numRef><c:f>PRIVATE</c:f><c:numCache><c:formatCode>0.0%</c:formatCode><c:ptCount val="2"/><c:pt idx="0"><c:v>0.29</c:v></c:pt><c:pt idx="1"><c:v>-0.005</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea>"#;
    let mut show = fixture(dir.path(), body, LOCAL, false).unwrap();
    assert!(!show.data.to_string().contains("PRIVATE"));
    assert_eq!(show.cues[0].layers[0].bounds, [100., 200., 1000., 500.]);
    let item = &items(&show, 0)[0];
    assert_eq!(item["type"], "chart");
    assert_eq!(item["chart"]["seriesName"], "Year");
    assert_eq!(
        grid(item),
        json!([
            ["｛show_name｝", "29%", "#00aa22ff"],
            ["B & C", "-0.5%", "#122345ff"]
        ])
    );
    let id = show.cues[0].id.clone();
    chart::write(
        show.data["slides"][&id]["items"].as_array_mut().unwrap(),
        Some(0),
        "line",
        "Edited: -4",
        "0",
    )
    .unwrap();
    show.compile().unwrap();
    assert_eq!(grid(&items(&show, 0)[0]), json!([["Edited", "-4"]]));
    assert_eq!(items(&show, 0)[0]["chart"]["seriesName"], "Year");
}

#[test]
fn multiple_series_form_titled_editable_charts_in_declared_order() {
    let dir = tempfile::tempdir().unwrap();
    let series = |name: &str, order: u8| {
        format!(
            r#"<c:ser><c:order val="{order}"/><c:tx><c:v>{name}</c:v></c:tx>
<c:cat><c:numLit><c:pt idx="0"><c:v>2026</c:v></c:pt></c:numLit></c:cat>
<c:val><c:numLit><c:pt idx="0"><c:v>{order}</c:v></c:pt></c:numLit></c:val></c:ser>"#
        )
    };
    let xml = format!(
        r#"<c:title><c:tx><c:rich><a:p><a:r><a:t>Study</a:t></a:r></a:p></c:rich></c:tx></c:title>
<c:plotArea><c:lineChart>{}{}</c:lineChart></c:plotArea>"#,
        series("Second", 1),
        series("First", 0)
    );
    let show = fixture(dir.path(), &xml, LOCAL, false).unwrap();
    let v = items(&show, 0);
    assert_eq!(v.len(), 5);
    assert_eq!(show.cues[0].text, "Study\nFirst\nSecond");
    assert_eq!(v[2]["chart"]["type"], "line");
    assert_eq!(grid(&v[2]), json!([["2026", "0"]]));
    assert_eq!(grid(&v[4]), json!([["2026", "1"]]));
    assert!(show.cues[0].layers[2].bounds[0] < show.cues[0].layers[4].bounds[0]);
    assert!(
        show.data["gpuiPptx"]["unsupported"]
            .to_string()
            .contains("series split")
    );
}

#[test]
fn external_missing_hidden_and_unsafe_chart_relationships_are_never_followed() {
    let dir = tempfile::tempdir().unwrap();
    let body = r#"<c:plotArea><c:pieChart><c:ser><c:val><c:numLit><c:pt idx="0"><c:v>9</c:v></c:pt></c:numLit></c:val></c:ser></c:pieChart></c:plotArea>"#;
    for link in [
        r#"TargetMode="External" Target="https://invalid.example/chart.xml""#,
        r#"Target="../charts/missing.xml""#,
    ] {
        let show = fixture(dir.path(), body, link, false).unwrap();
        assert!(items(&show, 0).is_empty());
        assert!(
            show.data["gpuiPptx"]["unsupported"]
                .to_string()
                .contains("linked charts")
        );
    }
    assert!(items(&fixture(dir.path(), body, LOCAL, true).unwrap(), 0).is_empty());
    assert!(fixture(dir.path(), body, r#"Target="../../../escape.xml""#, false).is_err());
}

#[test]
fn incomplete_and_oversized_caches_never_turn_into_plausible_zeroes() {
    let dir = tempfile::tempdir().unwrap();
    for cell in [
        r#"<c:ptCount val="2"/><c:pt idx="1"><c:v>2</c:v></c:pt>"#,
        r#"<c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="0"><c:v>9</c:v></c:pt>"#,
        r#"<c:pt idx="0"><c:v>NaN</c:v></c:pt>"#,
        r#"<c:pt idx="0"><c:v>1e80</c:v></c:pt>"#,
        r#"<c:ptCount val="999999999"/>"#,
        r#"<c:pt idx="999999999"><c:v>3</c:v></c:pt>"#,
        r#"<c:pt idx="0"><c:v>#REF!</c:v></c:pt>"#,
    ] {
        let body = format!(
            "<c:plotArea><c:barChart><c:ser><c:val><c:numLit>{cell}</c:numLit></c:val></c:ser></c:barChart></c:plotArea>"
        );
        let show = fixture(dir.path(), &body, LOCAL, false).unwrap();
        assert!(items(&show, 0).is_empty(), "{cell}");
        assert!(
            show.data["gpuiPptx"]["unsupported"]
                .to_string()
                .contains("invalid")
        );
    }
}

fn synthetic() -> Show {
    let mut show = Show::new(
        "Data",
        &[("Columns", ""), ("Line", ""), ("Pie", ""), ("Ring", "")],
    );
    for (i, (kind, hole, rows)) in [
        (
            "bar",
            "0",
            "North\t25\t#d64587\tPRIVATE\nEast\t-9\t#19b285\nSouth\t48\t#1c75e1",
        ),
        ("line", "0", "Early: 20%\nNoon: 37.5%\nLate: 29%"),
        ("pie", "0", "A & B: 2\nC: 3\nD: 4"),
        ("pie", "58", "午前: 30\n午後: 14\n夜: 8"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut source = vec![];
        chart::write(&mut source, None, kind, rows, hole).unwrap();
        source[0]["chart"]["seriesName"] = json!("Attendance");
        show.data["slides"][&show.cues[i].id]["items"] = json!(source);
    }
    show.compile().unwrap();
    show
}

#[test]
fn editable_chart_interoperability_fixture() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("Charts.pptx");
    let show = synthetic();
    let report = export::write(&show, &dest).unwrap();
    assert_eq!(report, "Exported 4 PowerPoint slides");
    let bytes = std::fs::read(&dest).unwrap();
    let members = unpack(&bytes);
    let types = std::str::from_utf8(&members["[Content_Types].xml"]).unwrap();
    for (idx, kind) in ["barChart", "lineChart", "pieChart", "doughnutChart"]
        .iter()
        .enumerate()
    {
        let n = idx + 1;
        for part in [
            format!("ppt/charts/chart{n}.xml"),
            format!("ppt/embeddings/values{n}.xlsx"),
        ] {
            assert!(types.contains(&part));
            assert!(members.contains_key(&part));
        }
        let chart = std::str::from_utf8(&members[&format!("ppt/charts/chart{n}.xml")]).unwrap();
        assert!(chart.contains(&format!("<c:{kind}>")));
        assert!(chart.contains("Data!$A$2:$A$4"));
        assert!(chart.contains("Data!$B$2:$B$4"));
        assert!(!chart.contains("PRIVATE"));
        let links =
            std::str::from_utf8(&members[&format!("ppt/charts/_rels/chart{n}.xml.rels")]).unwrap();
        assert!(links.contains(&format!("../embeddings/values{n}.xlsx")));
        assert!(!links.contains("TargetMode="));
        let workbook = unpack(&members[&format!("ppt/embeddings/values{n}.xlsx")]);
        assert_eq!(workbook.len(), 6);
        for xml in workbook.values() {
            let text = std::str::from_utf8(xml).unwrap();
            roxmltree::Document::parse(text).unwrap();
            assert!(!text.contains("PRIVATE"));
            assert!(!text.contains("TargetMode="));
        }
    }
    let ppt = futures::executor::block_on(Package::open(&dest)).unwrap();
    assert!(!ppt.parts.keys().any(|k| k.ends_with(".xlsx")));
    let imported = convert(&dest, &dir.path().join("imports")).unwrap();
    assert_eq!(imported.cues.len(), 4);
    assert_eq!(imported.data["gpuiPptx"]["unsupported"], json!([]));
    for (idx, kind) in ["bar", "line", "pie", "pie"].iter().enumerate() {
        let v = &items(&imported, idx)[0];
        assert_eq!(v["chart"]["type"], *kind);
        assert_eq!(v["chart"]["seriesName"], "Attendance");
        assert_eq!(
            imported.cues[idx].layers[0].bounds,
            show.cues[idx].layers[0].bounds
        );
        let original = grid(&items(&show, idx)[0]);
        let restored = grid(v);
        for row in 0..3 {
            assert_eq!(original[row][0], restored[row][0]);
            assert_eq!(original[row][1], restored[row][1]);
        }
    }
    assert_eq!(grid(&items(&imported, 0)[0])[1][2], "#19b285ff");
    assert_eq!(
        items(&imported, 3)[0]["chart"]["holeSize"].as_f64(),
        Some(58.)
    );
    if let Some(path) = std::env::var_os("FREESHOW_CHART_FIXTURE") {
        let mut out = std::fs::File::create_new(path).unwrap();
        std::io::Write::write_all(&mut out, &bytes).unwrap();
    }
}

#[test]
fn worksheet_labels_stay_literal_and_dynamic_chart_values_stay_private() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("Private.pptx");
    let mut show = Show::new("Chart privacy", &[("First", "")]);
    let mut source = vec![];
    chart::write(&mut source, None, "bar", "=A1+1: 5\n@Demo: 12", "0").unwrap();
    chart::write(&mut source, None, "line", "Secret: {variable_PRIVATE}", "0").unwrap();
    show.data["slides"][&show.cues[0].id]["items"] = json!(source);
    show.compile().unwrap();
    let status = export::write(&show, &dest).unwrap();
    assert!(status.contains("chart data omitted"));
    let entries = unpack(&std::fs::read(&dest).unwrap());
    assert!(!entries.contains_key("ppt/charts/chart2.xml"));
    assert!(
        !std::str::from_utf8(&entries["[Content_Types].xml"])
            .unwrap()
            .contains("chart2.xml")
    );
    let sheet = unpack(&entries["ppt/embeddings/values1.xlsx"]);
    let xml = std::str::from_utf8(&sheet["xl/worksheets/sheet1.xml"]).unwrap();
    assert!(xml.contains("=A1+1") && xml.contains("@Demo"));
    let doc = roxmltree::Document::parse(xml).unwrap();
    assert!(!doc.descendants().any(|n| n.has_tag_name("f")));
    let first = doc
        .descendants()
        .find(|n| n.attribute("r") == Some("A2"))
        .unwrap();
    assert_eq!(first.attribute("t"), Some("inlineStr"));
    assert!(
        entries
            .values()
            .all(|part| !String::from_utf8_lossy(part).contains("PRIVATE"))
    );
}

#[test]
fn excessive_series_leave_remaining_slide_content_available() {
    let dir = tempfile::tempdir().unwrap();
    let one =
        r#"<c:ser><c:val><c:numLit><c:pt idx="0"><c:v>1</c:v></c:pt></c:numLit></c:val></c:ser>"#;
    let body = format!(
        "<c:plotArea><c:lineChart>{}</c:lineChart></c:plotArea>",
        one.repeat(9)
    );
    let show = fixture(dir.path(), &body, LOCAL, false).unwrap();
    assert_eq!(show.cues.len(), 1);
    assert!(items(&show, 0).is_empty());
    assert!(
        show.data["gpuiPptx"]["unsupported"]
            .to_string()
            .contains("eight series")
    );
}
