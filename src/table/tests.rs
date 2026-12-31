use super::{
    Action, Draft, MAX_COLS, MAX_ROWS, MAX_TEXT, Table, axis, blank, delimited, dimensions, import,
    is_layer, powerpoint,
};
use crate::show::{Layer, Show};
use gpui::{TextAlign, rgba};
use serde_json::json;
use std::sync::Arc;

#[test]
fn upstream_show_shares_compiled_cells_and_preserves_metadata() {
    let mut show = Show::new("Roster", &[("Group", "")]);
    let key = show.cues[0].id.clone();
    let item = json!({
        "type":"table", "style":"font-size:40px;color:#eeeeee;",
        "align":"align-items:flex-end;text-align:right;",
        "table":{"headers":true, "borderWidth":3,"borderColor":"#abcdef88",
        "colWidths":[1,3],"rowHeights":[2,3],"rows":[
            {"cells":[{"text":"Role","style":"font-style:italic;background-color:rgba(1,2,3,0.2);"},{"text":"Leader"}]},
            {"cells":[{"text":"Welcome","custom":42},{"text":"Zoë"}]}]}
    });
    show.data["slides"][&key]["items"] = json!([item]);
    show.order().push(json!({"id":key}));
    show.compile().unwrap();
    let cue = &show.cues[0];
    assert_eq!(cue.text.as_str(), "Role\tLeader\nWelcome\tZoë");
    assert!(Arc::ptr_eq(&cue.layers, &show.cues[1].layers));
    let layer = &cue.layers[0];
    assert!(is_layer(layer) && !layer.editable);
    assert!(!layer.widget.as_ref().unwrap().ticking());
    let view = Table::read(&item).unwrap();
    assert_eq!(view.x, [0., 0.25, 1.]);
    assert_eq!(view.y, [0., 0.4, 1.]);
    assert_eq!(view.width, 3.);
    assert_eq!(view.border, rgba(0xabcdef88));
    let c = &view.cells[0];
    assert!(c.italic);
    assert_eq!(c.bg.unwrap().a, 0.2);
    assert_eq!(c.weight, 700.);
    assert_eq!(c.points, 40.);
    assert!(matches!(c.align, TextAlign::Right));
    assert_eq!(c.vertical, "bottom");
    let saved = show.export().unwrap();
    let copy = Show::parse(std::str::from_utf8(&saved).unwrap()).unwrap();
    assert_eq!(copy.data["slides"][&key]["items"][0], item);
}

#[test]
fn edit_tab_insert_and_style_without_replacing_unknown_fields() {
    let mut item = blank();
    item["table"]["rows"][0]["cells"][0] =
        json!({"text":"Role","style":"custom:value;text-decoration:line-through;", "unknown":23});
    let mut d = Draft::new(&item).unwrap();
    assert!(!d.changed("Role"));
    d.edit(&Action::Underline, "Host", None).unwrap();
    d.edit(&Action::Column(true), "Host", None).unwrap();
    d.edit(&Action::Cell(2, 3), "Name", None).unwrap();
    d.edit(&Action::Tab(false), "Last", None).unwrap();
    assert_eq!(d.cursor(), (3, 0));
    d.edit(&Action::Tab(true), "Next", None).unwrap();
    assert_eq!(d.text(), "Last");
    let mut layer = Layer::read(0, &item);
    layer.bounds[0] = 20.;
    d.commit(&mut item, "Final", &layer, true).unwrap();
    assert_eq!(dimensions(&item["table"]).unwrap(), (4, 4));
    assert_eq!(item["table"]["rows"][0]["cells"][0]["unknown"], 23);
    assert!(
        item["table"]["rows"][0]["cells"][0]["style"]
            .as_str()
            .unwrap()
            .contains("custom:value")
    );
    assert_eq!(Layer::read(0, &item).bounds[0], 20.);
    let t = Table::read(&item).unwrap();
    assert!(t.cells[0].strike && t.cells[0].underline && t.cells[1].underline);
    assert_eq!(t.cells[11].text.as_str(), "Final");
    assert_eq!(t.cells[12].text.as_str(), "Next");
}

#[test]
fn pasted_range_expands_and_failed_edits_are_atomic() {
    let mut item = blank();
    let mut draft = Draft::new(&item).unwrap();
    draft.edit(&Action::Cell(2, 2), "", None).unwrap();
    draft
        .edit(&Action::Paste, "", Some("A\tB\r\nC\tD\r\n"))
        .unwrap();
    assert_eq!(draft.text(), "A");
    assert!(
        draft
            .edit(&Action::Paste, "A", Some(&"\t".repeat(MAX_COLS)))
            .is_err()
    );
    assert!(
        draft
            .edit(&Action::Bold, &"a".repeat(MAX_TEXT + 1), None)
            .is_err()
    );
    let layer = Layer::read(0, &item);
    item["locked"] = json!(true);
    assert!(draft.commit(&mut item, "A", &layer, false).is_err());
    item["locked"] = json!(false);
    draft.commit(&mut item, "A", &layer, false).unwrap();
    assert_eq!(item["table"]["rows"][3]["cells"][3]["text"], "D");
    for action in [Action::Row(false), Action::Column(false)] {
        for _ in 0..3 {
            draft.edit(&action, "", None).unwrap();
        }
        assert!(draft.edit(&action, "", None).is_err());
    }
    assert_eq!(draft.cursor(), (0, 0));
}

#[test]
fn csv_quotes_multiline_repeated_header_and_limits() {
    let rows = import::rows("\u{feff}\"A,B\",\"C\"\"D\",\r\n\"one\r\ntwo\",三,\r\n", ',').unwrap();
    assert_eq!(rows[0], ["A,B", "C\"D", ""]);
    assert_eq!(rows[1], ["one\ntwo", "三", ""]);
    assert!(import::rows("\"open", ',').is_err());
    let records = (0..24)
        .map(|r| format!("{r},Seat {r}\n"))
        .collect::<String>();
    let show = delimited("Plan", &format!("No,Seat\n{records}"), ',').unwrap();
    assert_eq!(show.cues.len(), 3);
    assert_eq!(
        show.cues[2].text.as_str(),
        "No\tSeat\n22\tSeat 22\n23\tSeat 23"
    );
    assert!(dimensions(&json!({"rows":vec![json!({"cells":[{"text":""}]});MAX_ROWS+1]})).is_err());
    assert_eq!(axis(&json!([0, 3]), 2), [0., 0.5, 1.]);
}

#[test]
fn powerpoint_keeps_dimensions_and_leading_style_and_flags_merged_cells() {
    let xml=roxmltree::Document::parse(r#"<tbl><tblPr firstRow="1"/>
        <tblGrid><gridCol w="20"/><gridCol w="60"/></tblGrid>
        <tr h="10"><tc gridSpan="2"><txBody><p><pPr algn="r"/><r><rPr sz="1800" i="1"/><t>First</t></r><br/><r><t>Second</t></r></p></txBody>
        <tcPr anchor="b"><solidFill/></tcPr></tc><tc hMerge="1"/></tr></tbl>"#).unwrap();
    let (item, count, merged) = powerpoint(
        xml.root_element(),
        "width:720px;".to_owned(),
        1. / 6350.,
        |_| Some(0x112233ff),
    )
    .unwrap();
    assert_eq!(count, 2);
    assert!(merged);
    let t = Table::read(&item).unwrap();
    assert_eq!(t.x, [0., 0.25, 1.]);
    let c = &t.cells[0];
    assert_eq!(c.text.as_str(), "First\nSecond");
    assert_eq!(c.bg, Some(rgba(0x112233ff)));
    assert_eq!(c.points, 36.);
    assert_eq!(c.vertical, "bottom");
    assert!(matches!(c.align, TextAlign::Right) && c.italic);
}
