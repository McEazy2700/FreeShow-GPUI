//! A text handout follows the selected layout. Never serialize the original
//! show, speaker notes, hidden slides, file paths or live device state.
mod fonts;
mod writer;

use crate::show::Show;
use anyhow::{Result, ensure};
use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Weight};
use fonts::Subsets;
use std::{fmt::Write, sync::Arc};
use writer::Pdf;

struct Document {
    fonts: FontSystem,
    subsets: Subsets,
    pdf: Pdf,
    sheets: Vec<usize>,
    commands: String,
    y: f32,
}

impl Document {
    fn layout(&mut self, text: &str, size: f32, width: f32, bold: bool) -> Result<Buffer> {
        ensure!(
            text.len() <= 65_536,
            "Shorten slide text before exporting (64 KiB per slide)"
        );
        let mut lines = Buffer::new(&mut self.fonts, Metrics::new(size, (size * 1.42).ceil()));
        lines.set_size(&mut self.fonts, Some(width), None);
        let attrs = Attrs::new().family(Family::SansSerif).weight(if bold {
            Weight::BOLD
        } else {
            Weight::NORMAL
        });
        lines.set_text(&mut self.fonts, text, &attrs, Shaping::Advanced);
        lines.shape_until_scroll(&mut self.fonts, false);
        Ok(lines)
    }
    fn row(&mut self, line: &cosmic_text::LayoutRun<'_>, x: f32, baseline: f32) -> Result<()> {
        for g in line.glyphs {
            self.subsets.place(
                &mut self.pdf,
                &mut self.fonts,
                g,
                line.text,
                &mut self.commands,
                [x, 842. - baseline],
            )?;
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        if !self.commands.is_empty() {
            ensure!(self.sheets.len() < 1000, "PDF handout exceeds 1,000 pages");
            self.sheets.push(self.pdf.stream(&self.commands)?);
            self.commands.clear();
        }
        Ok(())
    }
    fn page(&mut self, title: &str) -> Result<()> {
        self.flush()?;
        self.commands.push_str("0.16 0.12 0.31 rg 0 756 595 86 re f\n0.33 0.73 0.79 rg 0 752 595 4 re f\n0.66 0.91 0.95 rg\n");
        let header = self.layout("FREESHOW    /    HANDOUT", 10., 350., true)?;
        for line in header.layout_runs() {
            self.row(&line, 42., 29.)?;
        }
        let number = self.layout(&format!("{:02}", self.sheets.len() + 1), 11., 48., true)?;
        for line in number.layout_runs() {
            self.row(&line, 517., 29.)?;
        }
        self.commands.push_str("1 1 1 rg\n");
        let mut size = 21.;
        ensure!(
            title.len() <= 4096,
            "Shorten the show name to fit the handout heading"
        );
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        loop {
            let label = self.layout(&title, size, 510., true)?;
            if label.layout_runs().count() <= 1 {
                for line in label.layout_runs() {
                    self.row(&line, 42., 63.)?;
                }
                break;
            }
            size -= 1.;
            ensure!(
                size >= 9.,
                "Shorten the show name to fit the handout heading"
            );
        }
        self.y = 115.;
        Ok(())
    }
    fn section(&mut self, group: &str, n: usize, continued: bool) -> Result<()> {
        ensure!(
            group.len() <= 4096,
            "Shorten the group name for the handout"
        );
        let group = group.split_whitespace().collect::<Vec<_>>().join(" ");
        let tag = format!(
            "{n:02}     {}{}",
            group,
            if continued { "   (continued)" } else { "" }
        );
        let label = self.layout(&tag, 10., 510., true)?;
        ensure!(
            label.layout_runs().count() <= 2,
            "Shorten the slide group name for the handout"
        );
        self.commands.push_str("0.28 0.20 0.57 rg\n");
        for line in label.layout_runs() {
            self.row(&line, 42., self.y + 11.)?;
            self.y += line.line_height;
        }
        self.commands.push_str("0.10 0.11 0.18 rg\n");
        self.y += 5.;
        Ok(())
    }
    fn show(&mut self, show: &Show) -> Result<()> {
        let mut started = false;
        for (i, cue) in show.cues.iter().enumerate().filter(|(_, c)| !c.disabled) {
            let text = cue.text.trim();
            let body = self.layout(
                if text.is_empty() {
                    "[No slide text]"
                } else {
                    text
                },
                14.,
                510.,
                false,
            )?;
            let h = body.layout_runs().map(|line| line.line_height).sum::<f32>();
            // Keep ordinary cues together. Very long passages split on a shaped line.
            if !started || self.y + 35. + h.min(640.) > 796. {
                self.page(show.name())?;
                started = true;
            }
            self.section(&cue.group, i + 1, false)?;
            for line in body.layout_runs() {
                if self.y + line.line_height > 796. {
                    self.page(show.name())?;
                    self.section(&cue.group, i + 1, true)?;
                }
                self.row(&line, 42., self.y + line.line_y - line.line_top)?;
                self.y += line.line_height;
            }
            writeln!(
                self.commands,
                "0.85 0.86 0.91 rg 42 {:.1} 510 0.6 re f",
                842. - self.y - 12.
            )?;
            self.y += 24.;
        }
        Ok(())
    }
}
pub fn render(shows: &[Arc<Show>]) -> Result<Vec<u8>> {
    let mut doc = Document {
        fonts: FontSystem::new(),
        subsets: Subsets::default(),
        pdf: Pdf::new(),
        sheets: vec![],
        commands: String::new(),
        y: 0.,
    };
    for show in shows {
        doc.show(show)?;
    }
    doc.flush()?;
    let fonts = doc.subsets.emit(&mut doc.pdf)?;
    doc.pdf.finish(&doc.sheets, &fonts)
}

#[cfg(test)]
mod tests {
    use super::{Arc, Show, render};
    use hayro::hayro_syntax::Pdf;
    #[test]
    fn enabled_layout_is_selectable_and_private_notes_are_excluded() {
        let mut a = Show::new(
            "Morning gathering",
            &[
                ("Welcome", "Welcome, friends.\nToday we meet in the garden."),
                ("Disabled", "SECRET"),
                ("Reading", "La lumière du matin.\n¡Buenos días, comunidad!"),
                ("Media", ""),
            ],
        );
        let id = a.cues[0].id.clone();
        a.data["slides"][&id]["notes"] = "PRIVATE".into();
        a.compile().unwrap();
        Arc::make_mut(&mut a.cues[1]).disabled = true;
        assert_eq!(a.cues[0].notes.as_ref(), "PRIVATE");
        let mut clean = a.clone();
        Arc::make_mut(&mut clean.cues[0]).notes = "".into();
        Arc::make_mut(&mut clean.cues[1]).text = "".into();
        let b = Arc::new(Show::new(
            "Afternoon",
            &[("Discussion", &"This is an extended reading.\n".repeat(72))],
        ));
        let bytes = render(&[Arc::new(a), b.clone()]).unwrap();
        assert_eq!(bytes, render(&[Arc::new(clean), b]).unwrap());
        let pdf = Pdf::new(bytes.clone()).unwrap();
        assert_eq!(pdf.pages().len(), 4);
        if let Some(p) = std::env::var_os("FREESHOW_PDF_FIXTURE") {
            use std::io::Write;
            std::fs::File::create_new(p)
                .unwrap()
                .write_all(&bytes)
                .unwrap();
        }
    }
    #[test]
    fn refuses_empty_handouts_and_oversized_slides() {
        let mut show = Show::new("Test", &[("A", "X")]);
        Arc::make_mut(&mut show.cues[0]).disabled = true;
        assert!(render(&[Arc::new(show)]).is_err());
        assert!(render(&[Arc::new(Show::new("Test", &[("A", &"X".repeat(65537))]))]).is_err());
    }
}
