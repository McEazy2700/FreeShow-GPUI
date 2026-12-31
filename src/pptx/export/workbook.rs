//! A new, two-column worksheet for PowerPoint's Edit Data command.
//! All labels are inline strings, including labels beginning with =, + or @.
//! No formulas, defined names, relationships to other workbooks or macros.
use super::{Compression, Result, ZipEntryBuilder, ZipFileWriter, chart::Data, escape, parts};

const CT: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"#;
const SML: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<fonts count="1"><font><sz val="11"/><name val="Arial"/></font></fonts>
<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="10" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs>
<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>
</styleSheet>"#;

fn label(reference: &str, content: &str) -> String {
    format!(
        r#"<c r="{reference}" t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#,
        escape(content)
    )
}

pub(super) async fn build(data: &Data) -> Result<Vec<u8>> {
    let mut zip = ZipFileWriter::new(Vec::new()).force_no_zip64();
    let last = data.points.len() + 1;
    let mut sheet = format!(
        r#"<worksheet xmlns="{SML}"><dimension ref="A1:B{last}"/><sheetData><row r="1">{}{}</row>"#,
        label("A1", "Label"),
        label("B1", &data.name)
    );
    let style = u8::from(data.percent);
    for (idx, point) in data.points.iter().enumerate() {
        let n = idx + 2;
        let category = label(&format!("A{n}"), &point.label);
        sheet.push_str(&format!(
            r#"<row r="{n}">{category}<c r="B{n}" t="n" s="{style}"><v>{}</v></c></row>"#,
            point.value
        ));
    }
    sheet.push_str("</sheetData></worksheet>");
    let workbook = format!(
        r#"<workbook xmlns="{SML}" xmlns:r="{OFFICE}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let links = parts::rel(1, "worksheet", "worksheets/sheet1.xml")
        + &parts::rel(2, "styles", "styles.xml");
    let workbook_links = parts::rels(&links);
    let root = parts::rels(&parts::rel(1, "officeDocument", "xl/workbook.xml"));
    for (name, xml) in [
        ("[Content_Types].xml", CT),
        ("_rels/.rels", &root),
        ("xl/workbook.xml", &workbook),
        ("xl/_rels/workbook.xml.rels", &workbook_links),
        ("xl/worksheets/sheet1.xml", &sheet),
        ("xl/styles.xml", STYLES),
    ] {
        zip.write_entry_whole(
            ZipEntryBuilder::new(name.to_owned().into(), Compression::Deflate),
            xml.as_bytes(),
        )
        .await?;
    }
    Ok(zip.close().await?)
}
