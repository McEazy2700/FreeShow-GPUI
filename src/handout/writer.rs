//! Small PDF 1.4 writer. Text is emitted through per-document glyph subsets.
//! PDF syntax receives only numbers, internal names and hexadecimal strings.
use anyhow::{Result, ensure};
use flate2::{Compression, write::ZlibEncoder};
use std::io::Write;
pub struct Pdf {
    data: Vec<u8>,
    offsets: Vec<usize>,
}
impl Pdf {
    pub fn new() -> Self {
        Self {
            data: b"%PDF-1.4\n%\xfa\xfb\xfc\xfd\n".to_vec(),
            offsets: vec![0, 0, 0],
        }
    }
    pub fn reserve(&mut self) -> usize {
        self.offsets.push(0);
        self.offsets.len() - 1
    }
    pub fn object(&mut self, id: usize, body: &str) -> Result<()> {
        self.offsets[id] = self.data.len();
        writeln!(self.data, "{id} 0 obj\n{body}\nendobj")?;
        Ok(())
    }
    pub fn stream(&mut self, body: &str) -> Result<usize> {
        let id = self.reserve();
        let mut compressed = ZlibEncoder::new(Vec::new(), Compression::fast());
        compressed.write_all(body.as_bytes())?;
        let zip = compressed.finish()?;
        self.offsets[id] = self.data.len();
        writeln!(
            self.data,
            "{id} 0 obj\n<< /Length {} /Filter /FlateDecode >>\nstream",
            zip.len()
        )?;
        self.data.extend_from_slice(&zip);
        self.data.extend_from_slice(b"\nendstream\nendobj\n");
        ensure!(
            self.data.len() <= 64 * 1024 * 1024,
            "PDF export exceeds 64 MiB"
        );
        Ok(id)
    }
    pub fn finish(mut self, sheets: &[usize], fonts: &str) -> Result<Vec<u8>> {
        ensure!(!sheets.is_empty(), "No enabled slides");
        self.object(1, "<< /Type /Catalog /Pages 2 0 R >>")?;
        let mut kids = String::new();
        for stream in sheets {
            let page = self.reserve();
            self.object(
                page,
                &format!("<< /Type /Page /Parent 2 0 R /Contents {stream} 0 R >>"),
            )?;
            kids.push_str(&format!("{page} 0 R "));
        }
        self.object(2,&format!("<< /Type /Pages /Count {} /Kids [{kids}] /MediaBox [0 0 595 842] /Resources << /Font << {fonts} >> >> >>",sheets.len()))?;
        let pos = self.data.len();
        let n = self.offsets.len();
        writeln!(self.data, "xref\n0 {n}\n0000000000 65535 f ")?;
        for offset in &self.offsets[1..] {
            ensure!(*offset > 0, "Unexpected empty PDF resource");
            writeln!(self.data, "{offset:010} 00000 n ")?;
        }
        writeln!(
            self.data,
            "trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{pos}\n%%EOF"
        )?;
        Ok(self.data)
    }
}
