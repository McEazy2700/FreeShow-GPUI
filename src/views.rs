//! Rows refer to source cue indices. Disabled entries and child slides never
//! renumber the remaining cues, even in filtered views.
use crate::Show;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak};

#[derive(Copy, Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Grid,
    Simple,
    Groups,
    Grouped,
    List,
    Lyrics,
    Text,
}
impl Mode {
    pub const ALL: [Self; 7] = [
        Self::Grid,
        Self::Simple,
        Self::Groups,
        Self::Grouped,
        Self::List,
        Self::Lyrics,
        Self::Text,
    ];
    pub fn tiled(self) -> bool {
        matches!(
            self,
            Self::Grid | Self::Simple | Self::Grouped | Self::Groups
        )
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Grid => "Grid",
            Self::Simple => "Simple",
            Self::Groups => "Groups",
            Self::Grouped => "Grouped",
            Self::List => "List",
            Self::Lyrics => "Lyrics",
            Self::Text => "Text",
        }
    }
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|v| *v == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}
#[derive(Default, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct Preferences {
    pub mode: Mode,
    pub display: Option<usize>,
    pub panes: crate::panes::Sizes,
    pub full_colors: bool,
    pub labels_disabled: bool,
    pub number_keys: bool,
    pub auto_letter_shortcut: bool,
    pub next_item: bool,
}
impl Preferences {
    pub fn read() -> Self {
        std::fs::read(crate::home().join("view.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> anyhow::Result<()> {
        crate::save(&crate::home().join("view.json"), &serde_json::to_vec(self)?)
    }
}
pub struct Rows {
    owner: Weak<Show>,
    mode: Mode,
    columns: usize,
    indices: Vec<usize>,
    starts: Vec<usize>,
}
impl Rows {
    pub fn new(s: &Arc<Show>, mode: Mode, columns: usize) -> Self {
        let mut indices = Vec::with_capacity(s.cues.len());
        let mut starts = vec![0];
        for (index, cue) in s.cues.iter().enumerate() {
            if (mode == Mode::Groups && cue.child)
                || (cue.disabled && (!mode.tiled() || mode == Mode::Simple))
            {
                continue;
            }
            let used = indices.len() - starts.last().unwrap();
            if used > 0
                && (!mode.tiled() || used >= columns || (mode == Mode::Grouped && !cue.child))
            {
                starts.push(indices.len());
            }
            indices.push(index);
        }
        if !indices.is_empty() {
            starts.push(indices.len());
        }
        Self {
            owner: Arc::downgrade(s),
            mode,
            columns,
            indices,
            starts,
        }
    }
    pub fn refresh(&mut self, s: &Arc<Show>, mode: Mode, columns: usize) {
        if !std::ptr::eq(self.owner.as_ptr(), Arc::as_ptr(s))
            || mode != self.mode
            || columns != self.columns
        {
            *self = Self::new(s, mode, columns);
        }
    }
    pub fn len(&self) -> usize {
        self.starts.len() - 1
    }
    pub fn row(&self, n: usize) -> &[usize] {
        if n >= self.len() {
            return &[];
        }
        &self.indices[self.starts[n]..self.starts[n + 1]]
    }
    pub fn locate(&self, cue: usize) -> (usize, usize) {
        let i = self
            .indices
            .partition_point(|n| *n <= cue)
            .saturating_sub(1);
        let row = self.starts.partition_point(|n| *n <= i).saturating_sub(1);
        (row, i - self.starts[row])
    }
    pub fn vertical(&self, cue: usize, dir: i32) -> Option<usize> {
        let (row, col) = self.locate(cue);
        let target = self.row(row.checked_add_signed(dir as isize)?);
        target.get(col).or_else(|| target.last()).copied()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modes_keep_source_indices_and_child_groups() {
        let mut s = Show::new("Show", &[("A", "1"), ("B", "2"), ("C", "3"), ("D", "4")]);
        let parent = s.cues[1].id.clone();
        s.data["slides"][parent]["children"] = serde_json::json!([s.cues[2].id]);
        s.order().remove(2);
        s.order()[0]["disabled"] = serde_json::json!(true);
        s.compile().unwrap();
        let show = Arc::new(s);
        let mut rows = Rows::new(&show, Mode::Grid, 3);
        assert_eq!(rows.row(0), [0, 1, 2]);
        assert_eq!(rows.vertical(2, 1), Some(3));
        rows.refresh(&show, Mode::Grouped, 4);
        assert_eq!(rows.row(1), [1, 2]);
        assert_eq!(rows.locate(3), (2, 0));
        rows.refresh(&show, Mode::Groups, 4);
        assert_eq!(rows.row(0), [0, 1, 3]);
        rows.refresh(&show, Mode::Simple, 4);
        assert_eq!(rows.row(0), [1, 2, 3]);
        for mode in [Mode::List, Mode::Text, Mode::Lyrics] {
            rows.refresh(&show, mode, 6);
            assert_eq!(rows.len(), 3);
            assert_eq!(rows.row(2), [3]);
            assert_eq!(rows.vertical(2, -1), Some(1));
        }
    }
}
