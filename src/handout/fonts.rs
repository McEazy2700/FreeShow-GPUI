use super::writer::Pdf;
use anyhow::{Context, Result, ensure};
use cosmic_text::{
    FontSystem, LayoutGlyph,
    ttf_parser::{GlyphId, OutlineBuilder},
};
use std::{collections::HashMap, fmt::Write};
const SIZE: usize = 200;
struct Trace {
    paths: String,
    s: f32,
    prev: [f32; 2],
}
impl Trace {
    fn pair(&mut self, x: f32, y: f32) {
        let _ = write!(self.paths, "{:.2} {:.2} ", x * self.s, y * self.s);
        self.prev = [x, y];
    }
}
impl OutlineBuilder for Trace {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pair(x, y);
        self.paths.push_str("m\n")
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pair(x, y);
        self.paths.push_str("l\n")
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let [a, b] = self.prev;
        self.curve_to(
            (a + 2. * x1) / 3.,
            (b + 2. * y1) / 3.,
            (x + 2. * x1) / 3.,
            (y + 2. * y1) / 3.,
            x,
            y,
        );
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pair(x1, y1);
        self.pair(x2, y2);
        self.pair(x, y);
        self.paths.push_str("c\n");
    }
    fn close(&mut self) {
        self.paths.push_str("h\n")
    }
}
struct Glyph {
    stream: usize,
    width: u16,
    unicode: String,
}
#[derive(Default)]
pub(super) struct Subsets {
    index: HashMap<(cosmic_text::fontdb::ID, u16, String), usize>,
    glyphs: Vec<Glyph>,
}
impl Subsets {
    pub fn place(
        &mut self,
        pdf: &mut Pdf,
        fonts: &mut FontSystem,
        g: &LayoutGlyph,
        text: &str,
        out: &mut String,
        origin: [f32; 2],
    ) -> Result<()> {
        let raw = text.get(g.start..g.end).context("Invalid text cluster")?;
        ensure!(
            raw.len() <= 256 && raw.encode_utf16().count() <= 64,
            "A text cluster exceeds the PDF character limit"
        );
        if raw.trim().is_empty() {
            return Ok(());
        }
        ensure!(
            g.glyph_id != 0,
            "Install a font covering {raw:?} before printing"
        );
        let key = (g.font_id, g.glyph_id, raw.to_owned());
        let n = if let Some(i) = self.index.get(&key) {
            *i
        } else {
            let n = self.glyphs.len();
            ensure!(n < 16000, "Too many distinct glyphs for one document");
            let font = fonts
                .get_font(g.font_id)
                .context("Font no longer available")?;
            let face = font.rustybuzz();
            let id = GlyphId(g.glyph_id);
            let s = 1000. / face.units_per_em() as f32;
            let mut trace = Trace {
                paths: String::new(),
                s,
                prev: [0.; 2],
            };
            let bbox = face
                .outline_glyph(id, &mut trace)
                .with_context(|| format!("No printable outline for {raw:?}"))?;
            let width = (face.glyph_hor_advance(id).unwrap_or(0) as f32 * s).round() as u16;
            let left = (bbox.x_min as f32 * s).floor();
            let bottom = (bbox.y_min as f32 * s).floor();
            let right = (bbox.x_max as f32 * s).ceil();
            let top = (bbox.y_max as f32 * s).ceil();
            let stream = pdf.stream(&format!(
                "{width} 0 {left} {bottom} {right} {top} d1\n{}f\n",
                trace.paths
            ))?;
            let unicode = raw.encode_utf16().map(|v| format!("{v:04X}")).collect();
            self.glyphs.push(Glyph {
                stream,
                width,
                unicode,
            });
            self.index.insert(key, n);
            n
        };
        let x = origin[0] + g.x + g.x_offset * g.font_size;
        let y = origin[1] - g.y + g.y_offset * g.font_size;
        writeln!(
            out,
            "BT /F{} {:.2} Tf 1 0 0 1 {x:.2} {y:.2} Tm <{:02X}> Tj ET",
            n / SIZE,
            g.font_size,
            1 + n % SIZE
        )?;
        Ok(())
    }
    pub fn emit(self, pdf: &mut Pdf) -> Result<String> {
        let mut resources = String::new();
        for (group, chunk) in self.glyphs.chunks(SIZE).enumerate() {
            let mut chars = String::new();
            let mut widths = String::new();
            let mut names = String::new();
            let mut cmap = String::from(
                "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /FSUnicode def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n",
            );
            for (i, g) in chunk.iter().enumerate() {
                let id = i + 1;
                write!(chars, "/g{id} {} 0 R ", g.stream)?;
                write!(names, "/g{id} ")?;
                write!(widths, "{} ", g.width)?;
                if i % 100 == 0 {
                    writeln!(cmap, "{} beginbfchar", (chunk.len() - i).min(100))?
                }
                writeln!(cmap, "<{id:02X}> <{}>", g.unicode)?;
                if id % 100 == 0 || id == chunk.len() {
                    cmap.push_str("endbfchar\n")
                }
            }
            cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
            let map = pdf.stream(&cmap)?;
            let id = pdf.reserve();
            pdf.object(id,&format!("<< /Type /Font /Subtype /Type3 /Name /F{group} /FontBBox [-3000 -2000 4000 4000] /FontMatrix [0.001 0 0 0.001 0 0] /FirstChar 1 /LastChar {} /Widths [{widths}] /CharProcs << {chars} >> /Encoding << /Type /Encoding /Differences [1 {names}] >> /Resources << >> /ToUnicode {map} 0 R >>",chunk.len()))?;
            write!(resources, "/F{group} {id} 0 R ")?;
        }
        Ok(resources)
    }
}
