//! Each occurrence receives its own chart part, cache and small, local data
//! sheet. Editing one slide in PowerPoint never changes another occurrence.
use super::*;
use crate::decoration::paint;
use gpui::{Rgba, rgb};

const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const COLORS: [u32; 8] = [
    0x3b82f6, 0x10b981, 0xf59e0b, 0xec4899, 0x8b5cf6, 0xf43f5e, 0x06b6d4, 0x14b8a6,
];

pub(super) struct Point {
    pub label: String,
    pub value: f64,
    color: Rgba,
}
pub(super) struct Data {
    pub name: String,
    pub points: Vec<Point>,
    pub percent: bool,
    kind: &'static str,
    hole: u32,
}

fn number(raw: &str) -> Option<f64> {
    raw.trim()
        .trim_end_matches('%')
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && v.abs() <= 1e25)
}

impl Data {
    fn read(item: &V, work: &mut Work) -> Result<Self> {
        let chart = &item["chart"];
        let raw = string(&chart["data"]).trim();
        ensure!(
            raw.len() <= 65536 && !raw.contains(['{', '}']),
            "Dynamic or oversized chart"
        );
        // Keep only the label, value and optional point colour. Never copy
        // auxiliary columns, hidden workbook formulas or source metadata.
        let mut rows: Vec<Vec<String>> = if raw.starts_with('[') {
            let values: Vec<Vec<V>> = serde_json::from_str(raw)?;
            values
                .into_iter()
                .map(|row| {
                    row.into_iter()
                        .take(3)
                        .map(|v| match v {
                            V::String(s) => s,
                            V::Number(n) => n.to_string(),
                            _ => String::new(),
                        })
                        .collect()
                })
                .collect()
        } else {
            crate::chart::edit_text(raw)?
                .lines()
                .map(|r| r.split('\t').take(3).map(str::to_owned).collect())
                .collect()
        };
        if rows.first().is_some_and(|r| {
            r.first().is_some_and(|v| v == "Label") && r.get(1).and_then(|s| number(s)).is_none()
        }) {
            rows.remove(0);
        }
        ensure!(
            (1..=256).contains(&rows.len()),
            "PowerPoint expects 1–256 chart points"
        );
        let count = rows
            .iter()
            .filter(|r| r.get(1).is_some_and(|v| v.trim_end().ends_with('%')))
            .count();
        let percent = count == rows.len();
        if count > 0 && !percent {
            work.warn("mixed number formats");
        }
        let hole = chart["holeSize"].as_f64().unwrap_or(0.);
        let kind = match string(&chart["type"]) {
            "pie" if hole > 0. => "doughnutChart",
            "pie" => "pieChart",
            "line" => "lineChart",
            _ => "barChart",
        };
        if kind == "doughnutChart" && !(10.0..=90.0).contains(&hole) {
            work.warn("doughnut size adjusted");
        }
        let mut points = Vec::new();
        for (idx, row) in rows.iter().enumerate() {
            let value = row
                .get(1)
                .and_then(|s| number(s))
                .context("Non-numeric chart value")?;
            let label = row.first().context("No category")?.clone();
            let color = row
                .get(2)
                .and_then(|s| paint(s))
                .unwrap_or_else(|| rgb(COLORS[idx % COLORS.len()]));
            points.push(Point {
                label,
                value: if percent { value / 100. } else { value },
                color,
            });
        }
        if matches!(kind, "pieChart" | "doughnutChart") && points.iter().any(|p| p.value < 0.) {
            work.warn("negative pie values");
        }
        let name = chart["seriesName"]
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 2048
                    && !s.contains(['{', '}', '\\'])
                    && !s.starts_with('/')
            })
            .unwrap_or("Value")
            .to_owned();
        Ok(Self {
            name,
            points,
            percent,
            kind,
            hole: hole.round().clamp(10., 90.) as u32,
        })
    }

    fn xml(&self, layer: &Layer, opacity: f32) -> String {
        let n = self.points.len();
        let last = n + 1;
        let name = escape(&self.name);
        let format = if self.percent { "0.##%" } else { "General" };
        let mut categories = String::new();
        let mut values = String::new();
        let mut colors = String::new();
        let line = self.kind == "lineChart";
        let circular = matches!(self.kind, "pieChart" | "doughnutChart");
        for (i, point) in self.points.iter().enumerate() {
            categories.push_str(&format!(
                r#"<c:pt idx="{i}"><c:v>{}</c:v></c:pt>"#,
                escape(&point.label)
            ));
            values.push_str(&format!(
                r#"<c:pt idx="{i}"><c:v>{}</c:v></c:pt>"#,
                point.value
            ));
            let fill = drawing::solid(point.color, opacity);
            let paint = if line {
                format!(
                    r#"<c:marker><c:symbol val="circle"/><c:size val="7"/><c:spPr>{fill}<a:ln><a:noFill/></a:ln></c:spPr></c:marker>"#
                )
            } else {
                format!("<c:spPr>{fill}<a:ln><a:noFill/></a:ln></c:spPr>")
            };
            colors.push_str(&format!(r#"<c:dPt><c:idx val="{i}"/>{paint}</c:dPt>"#));
        }
        let mut series = format!(
            r#"<c:ser><c:idx val="0"/><c:order val="0"/>
<c:tx><c:strRef><c:f>Data!$B$1</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>{name}</c:v></c:pt></c:strCache></c:strRef></c:tx>"#
        );
        if line {
            let first = drawing::solid(self.points[0].color, opacity);
            series.push_str(&format!(r#"<c:spPr><a:ln w="25400">{first}</a:ln></c:spPr><c:marker><c:symbol val="circle"/><c:size val="7"/></c:marker>"#));
        } else if !circular {
            series.push_str(r#"<c:invertIfNegative val="0"/>"#);
        }
        series.push_str(&format!(r#"{colors}
<c:cat><c:strRef><c:f>Data!$A$2:$A${last}</c:f><c:strCache><c:ptCount val="{n}"/>{categories}</c:strCache></c:strRef></c:cat>
<c:val><c:numRef><c:f>Data!$B$2:$B${last}</c:f><c:numCache><c:formatCode>{format}</c:formatCode><c:ptCount val="{n}"/>{values}</c:numCache></c:numRef></c:val>
</c:ser>"#));
        let labels = if circular {
            r#"<c:dLbls><c:showLegendKey val="0"/><c:showVal val="0"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="1"/></c:dLbls>"#
        } else {
            r#"<c:dLbls><c:showLegendKey val="0"/><c:showVal val="1"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="0"/></c:dLbls>"#
        };
        let ids = r#"<c:axId val="1"/><c:axId val="2"/>"#;
        let plot = match self.kind {
            "barChart" => format!(
                r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="1"/>{series}{labels}<c:gapWidth val="60"/>{ids}</c:barChart>"#
            ),
            "lineChart" => format!(
                r#"<c:lineChart><c:grouping val="standard"/><c:varyColors val="0"/>{series}{labels}<c:marker val="1"/><c:smooth val="0"/>{ids}</c:lineChart>"#
            ),
            "doughnutChart" => format!(
                r#"<c:doughnutChart><c:varyColors val="1"/>{series}{labels}<c:firstSliceAng val="0"/><c:holeSize val="{}"/></c:doughnutChart>"#,
                self.hole
            ),
            _ => format!(
                r#"<c:pieChart><c:varyColors val="1"/>{series}{labels}<c:firstSliceAng val="0"/></c:pieChart>"#
            ),
        };
        let (axes, legend) = if circular {
            (
                String::new(),
                r#"<c:legend><c:legendPos val="b"/><c:overlay val="0"/></c:legend>"#,
            )
        } else {
            (
                format!(
                    r#"<c:catAx><c:axId val="1"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:tickLblPos val="low"/><c:crossAx val="2"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/></c:catAx>
<c:valAx><c:axId val="2"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:majorGridlines/><c:numFmt formatCode="{format}" sourceLinked="0"/><c:tickLblPos val="nextTo"/><c:crossAx val="1"/><c:crosses val="autoZero"/><c:crossBetween val="between"/></c:valAx>"#
                ),
                "",
            )
        };
        let ink = drawing::solid(rgb(layer.fg), opacity);
        let size = (layer.bounds[3] * 1.65).clamp(600., 1800.).round() as u32;
        format!(
            r#"<c:chartSpace xmlns:c="{CHART}" {NS}>
<c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/>{plot}{axes}</c:plotArea>{legend}<c:plotVisOnly val="1"/><c:dispBlanksAs val="gap"/></c:chart>
<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr>
<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="{size}">{ink}</a:defRPr></a:pPr><a:endParaRPr/></a:p></c:txPr>
<c:externalData r:id="rId1"><c:autoUpdate val="0"/></c:externalData>
</c:chartSpace>"#
        )
    }
}

impl Deck<'_> {
    pub(super) async fn chart(
        &mut self,
        id: usize,
        layer: &Layer,
        source: &V,
        opacity: f32,
    ) -> Result<Option<(String, String)>> {
        let Ok(data) = Data::read(source, &mut self.work) else {
            self.work.warn("dynamic or invalid chart data omitted");
            return Ok(None);
        };
        self.work.spend(data.points.len() * 3)?;
        ensure!(self.chart_count < 1000, "Export at most 1,000 charts");
        self.chart_count += 1;
        let n = self.chart_count;
        let chart = data.xml(layer, opacity);
        self.xml(format!("ppt/charts/chart{n}.xml"), &chart).await?;
        let target = format!("../embeddings/values{n}.xlsx");
        let links = parts::rels(&parts::rel(1, "package", &target));
        self.xml(format!("ppt/charts/_rels/chart{n}.xml.rels"), &links)
            .await?;
        let workbook = workbook::build(&data).await?;
        self.entry(
            format!("ppt/embeddings/values{n}.xlsx"),
            &workbook,
            Compression::Stored,
        )
        .await?;
        let placement = xfrm(layer.bounds);
        let frame = format!(
            r#"<p:graphicFrame><p:nvGraphicFramePr>
<p:cNvPr id="{id}" name="Chart {id}"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
<p:xfrm>{placement}</p:xfrm><a:graphic><a:graphicData uri="{CHART}"><c:chart xmlns:c="{CHART}" r:id="rId{id}"/></a:graphicData></a:graphic></p:graphicFrame>"#
        );
        let link = parts::rel(id, "chart", &format!("../charts/chart{n}.xml"));
        Ok(Some((frame, link)))
    }
}
