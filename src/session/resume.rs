//! Private operator position. This file is deliberately separate from the
//! interchange document and never authorizes playback, actions or an output.
use super::{Project, Writer, save_json};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize)]
struct Resume {
    show: usize,
    key: String,
    layout: String,
    cue: usize,
    slide: String,
}

impl Writer {
    fn resume_path(&self) -> Option<PathBuf> {
        let path = self.path();
        // Recovery and parallel sessions must not update the primary profile.
        (self.guard.is_some() && path.file_name()? == "session.json" && path.is_file())
            .then(|| path.with_file_name("selection.json"))
    }
    pub fn remember(&self, p: &Project, show: usize, cue: usize) -> Result<()> {
        let Some(path) = self.resume_path() else {
            return Ok(());
        };
        let Some(item) = p.shows.get(show) else {
            return Ok(());
        };
        let Some(slide) = item.cues.get(cue) else {
            return Ok(());
        };
        let resume = Resume {
            show,
            key: item.key.clone(),
            layout: item.layout().into(),
            cue,
            slide: slide.id.clone(),
        };
        if serde_json::to_vec(&resume)?.len() <= 8192 {
            save_json(&path, &resume)?;
        }
        Ok(())
    }

    pub fn position(&self, p: &Project) -> Option<(usize, usize)> {
        use std::io::Read;
        let f = std::fs::File::open(self.resume_path()?).ok()?;
        let resume: Resume = serde_json::from_reader(f.take(8193)).ok()?;
        let show = p.shows.get(resume.show)?;
        if show.key != resume.key || show.layout() != resume.layout {
            return None;
        }
        let slide = show.cues.get(resume.cue)?;
        (slide.id == resume.slide).then_some((resume.show, resume.cue))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_matching_primary_session_recovers_the_selected_occurrence() {
        let dir = tempfile::tempdir().unwrap();
        let (project, writer, _) = Writer::open(dir.path());
        assert!(writer.fresh);
        assert!(writer.position(&project).is_none());
        writer.enqueue(&project);
        writer.flush().unwrap();
        writer.remember(&project, 1, 7).unwrap();
        let (other, parallel, _) = Writer::open(dir.path());
        assert!(!parallel.fresh);
        assert!(parallel.position(&other).is_none());
        parallel.remember(&other, 0, 0).unwrap();
        drop(parallel);
        drop(writer);
        let (mut loaded, writer, _) = Writer::open(dir.path());
        assert!(!writer.fresh);
        assert_eq!(writer.position(&loaded), Some((1, 7)));
        loaded.shows.swap(0, 1);
        assert!(writer.position(&loaded).is_none());
        loaded.shows.swap(0, 1);
        let path = writer.resume_path().unwrap();
        std::fs::write(&path, b"{").unwrap();
        assert!(writer.position(&loaded).is_none());
        std::fs::write(path, vec![b'a'; 9000]).unwrap();
        assert!(writer.position(&loaded).is_none());
    }
}
