//! OPC content types and relationships for a blank-layout presentation.
//! All package member names are generated here, never from project paths.
use super::*;

const CT: &str = "application/vnd.openxmlformats-officedocument.presentationml";
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const MASTER_RELS: &str = r#"<p:clrMap accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" bg1="lt1" bg2="lt2" folHlink="folHlink" hlink="hlink" tx1="dk1" tx2="dk2"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst>"#;

pub(super) fn rels(data: &str) -> String {
    format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{data}</Relationships>"#
    )
}
pub(super) fn rel(i: usize, kind: &str, target: &str) -> String {
    format!(
        r#"<Relationship Id="rId{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/>"#
    )
}
fn theme() -> String {
    let colors = [
        ("dk1", "000000"),
        ("lt1", "FFFFFF"),
        ("dk2", "202534"),
        ("lt2", "F4F4FA"),
        ("accent1", "E41484"),
        ("accent2", "3364D2"),
        ("accent3", "168166"),
        ("accent4", "E18A30"),
        ("accent5", "8956C9"),
        ("accent6", "4487CA"),
        ("hlink", "0563C1"),
        ("folHlink", "954F72"),
    ]
    .into_iter()
    .map(|(tag, hex)| format!(r#"<a:{tag}><a:srgbClr val="{hex}"/></a:{tag}>"#))
    .collect::<String>();
    let font = r#"<a:latin typeface="Arial"/><a:ea typeface=""/><a:cs typeface=""/>"#;
    let fill = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    let fills = fill.repeat(3);
    let lines = [6350, 12700, 19050]
        .into_iter()
        .map(|w| format!(r#"<a:ln w="{w}">{fill}<a:prstDash val="solid"/></a:ln>"#))
        .collect::<String>();
    let effects = "<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3);
    format!(
        r#"<a:theme xmlns:a="{DRAWING}" name="FreeShow">
<a:themeElements>
<a:clrScheme name="FreeShow">{colors}</a:clrScheme>
<a:fontScheme name="FreeShow"><a:majorFont>{font}</a:majorFont><a:minorFont>{font}</a:minorFont></a:fontScheme>
<a:fmtScheme name="FreeShow">
<a:fillStyleLst>{fills}</a:fillStyleLst><a:lnStyleLst>{lines}</a:lnStyleLst>
<a:effectStyleLst>{effects}</a:effectStyleLst><a:bgFillStyleLst>{fills}</a:bgFillStyleLst>
</a:fmtScheme>
</a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>"#
    )
}

impl Deck<'_> {
    pub(super) async fn structure(&mut self, count: usize) -> Result<()> {
        let mut types = format!(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Default Extension="png" ContentType="image/png"/><Default Extension="jpg" ContentType="image/jpeg"/>
<Override PartName="/ppt/presentation.xml" ContentType="{CT}.presentation.main+xml"/>
<Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="{CT}.slideLayout+xml"/>
<Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="{CT}.slideMaster+xml"/>
<Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>"#
        );
        for n in 1..=self.chart_count {
            types.push_str(&format!(r#"<Override PartName="/ppt/charts/chart{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/>
<Override PartName="/ppt/embeddings/values{n}.xlsx" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"/>"#));
        }
        let mut list = String::new();
        let mut presentation = rel(1, "slideMaster", "slideMasters/slideMaster1.xml");
        for index in 1..=count {
            let rid = index + 1;
            let id = index + 255;
            list.push_str(&format!(r#"<p:sldId id="{id}" r:id="rId{rid}"/>"#));
            types.push_str(&format!(r#"<Override PartName="/ppt/slides/slide{index}.xml" ContentType="{CT}.slide+xml"/>"#));
            presentation.push_str(&rel(rid, "slide", &format!("slides/slide{index}.xml")));
        }
        types.push_str("</Types>");
        self.xml("[Content_Types].xml", &types).await?;
        self.xml(
            "_rels/.rels",
            &rels(&rel(1, "officeDocument", "ppt/presentation.xml")),
        )
        .await?;
        self.xml(
            "ppt/presentation.xml",
            &format!(
                r#"<p:presentation {NS}>
<p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst>
<p:sldIdLst>{list}</p:sldIdLst>
<p:sldSz cx="12192000" cy="6858000" type="screen16x9"/><p:notesSz cx="6858000" cy="9144000"/>
</p:presentation>"#
            ),
        )
        .await?;
        self.xml("ppt/_rels/presentation.xml.rels", &rels(&presentation))
            .await?;
        self.xml("ppt/theme/theme1.xml", &theme()).await?;
        self.xml(
            "ppt/slideLayouts/slideLayout1.xml",
            &format!(
                r#"<p:sldLayout {NS} type="blank" preserve="1">
<p:cSld name="Blank">{TREE}</p:spTree></p:cSld>
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#
            ),
        )
        .await?;
        self.xml(
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            &rels(&rel(1, "slideMaster", "../slideMasters/slideMaster1.xml")),
        )
        .await?;
        self.xml(
            "ppt/slideMasters/slideMaster1.xml",
            &format!(
                r#"<p:sldMaster {NS}>
<p:cSld>{TREE}</p:spTree></p:cSld>{MASTER_RELS}
<p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles></p:sldMaster>"#
            ),
        )
        .await?;
        let links = rel(1, "slideLayout", "../slideLayouts/slideLayout1.xml")
            + &rel(2, "theme", "../theme/theme1.xml");
        self.xml(
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            &rels(&links),
        )
        .await
    }
}
