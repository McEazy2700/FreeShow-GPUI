//! A session-only, virtualized view of an entire project. A row's show is
//! an occurrence in the project, never a lookup by display name or slide ID.
#[cfg(test)]
mod tests;
mod view;
use crate::{
    Cmd, Desk, Project, Show, V, string,
    views::{Mode, Rows},
};
use anyhow::{Result, ensure};
use gpui::{
    ClickEvent, Context, ListAlignment, ListOffset, ListScrollEvent, ListState, Window, px,
};
use std::{
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Line {
    // before=None means a trailing manifest entry.
    Extra { before: Option<usize>, slot: usize },
    Heading(usize),
    Slides(usize, usize),
    Notes(usize),
}

fn extras(p: &Project, before: Option<usize>) -> &[V] {
    let Some(doc) = p.interchange_data.as_deref() else {
        return &[];
    };
    let entries = match before {
        Some(i) => {
            let Some(s) = p.shows.get(i) else {
                return &[];
            };
            &doc["entries"][&s.key]["before"]
        }
        None => &doc["after"],
    };
    entries.as_array().map_or(&[], Vec::as_slice)
}
fn reference<'a>(p: &'a Project, show: &Show) -> &'a V {
    p.interchange_data
        .as_deref()
        .map_or(&V::Null, |m| &m["entries"][&show.key]["entry"])
}
fn notes(s: &Show) -> &str {
    string(&s.data["layouts"][s.layout()]["notes"]).trim()
}

struct Entry {
    heading: usize,
    rows: Rows,
}
#[derive(Default)]
struct Book {
    entries: Vec<Entry>,
    lines: Vec<Line>,
}
impl Book {
    fn new(p: &Project, mode: Mode) -> Self {
        let mut book = Self::default();
        for (i, s) in p.shows.iter().enumerate() {
            book.add_extras(p, Some(i));
            let rows = Rows::new(s, mode, p.cols.max(1));
            let heading = book.lines.len();
            book.lines.push(Line::Heading(i));
            book.lines
                .extend((0..rows.len()).map(|row| Line::Slides(i, row)));
            if !notes(s).is_empty() {
                book.lines.push(Line::Notes(i));
            }
            book.entries.push(Entry { heading, rows });
        }
        book.add_extras(p, None);
        book
    }
    fn add_extras(&mut self, p: &Project, before: Option<usize>) {
        self.lines
            .extend((0..extras(p, before).len()).map(|slot| Line::Extra { before, slot }));
    }
    fn show_at(&self, row: usize) -> Option<usize> {
        match *self.lines.get(row)? {
            Line::Heading(i) | Line::Slides(i, _) | Line::Notes(i) => Some(i),
            Line::Extra { before, .. } => before,
        }
    }
    fn locate(&self, i: usize, cue: usize) -> Option<usize> {
        let sheet = self.entries.get(i)?;
        if sheet.rows.len() == 0 {
            return Some(sheet.heading);
        }
        Some(sheet.heading + 1 + sheet.rows.locate(cue).0)
    }
}

pub(crate) struct Panel {
    open: bool,
    list: ListState,
    stamp: Option<(u64, Mode, usize)>,
    book: Book,
    visible: Option<usize>,
    last_scroll: Option<Instant>,
    jump: bool,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            open: false,
            list: ListState::new(0, ListAlignment::Top, px(180.)),
            stamp: None,
            book: Book::default(),
            visible: None,
            last_scroll: None,
            jump: false,
        }
    }
}
impl Panel {
    pub(crate) fn follow(&mut self) {
        self.jump = self.open;
    }
    fn prepare(&mut self, p: &Project, mode: Mode, revision: u64, show: usize, cue: usize) {
        let stamp = (revision, mode, p.cols);
        let rebuild = self.stamp != Some(stamp);
        if rebuild {
            self.book = Book::new(p, mode);
            self.stamp = Some(stamp);
            self.list.reset(self.book.lines.len());
        }
        if !self.jump && !rebuild {
            return;
        }
        self.jump = false;
        let Some(index) = self.book.locate(show, cue) else {
            return;
        };
        self.visible = Some(show);
        // Give a wheel gesture priority over briefly changing live values.
        // Jump directly to unmeasured rows instead of laying out every show.
        let viewport = self.list.viewport_bounds();
        let shown = self
            .list
            .bounds_for_item(index)
            .is_some_and(|r| r.top() >= viewport.top() && r.bottom() <= viewport.bottom());
        if !rebuild
            && (shown
                || self
                    .last_scroll
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(450)))
        {
            return;
        }
        let item_ix = if show == 0 && cue == 0 {
            0
        } else if index == self.book.entries[show].heading + 1 {
            index - 1
        } else {
            index
        };
        self.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(0.),
        });
    }
}

#[derive(Clone)]
struct Target {
    owner: Weak<Show>,
    show: usize,
    cue: usize,
}
impl Target {
    fn new(owner: &Arc<Show>, show: usize, cue: usize) -> Self {
        Self {
            owner: Arc::downgrade(owner),
            show,
            cue,
        }
    }
    fn valid(&self, p: &Project) -> bool {
        p.shows.get(self.show).is_some_and(|s| {
            std::ptr::eq(self.owner.as_ptr(), Arc::as_ptr(s)) && self.cue < s.cues.len()
        })
    }
}

impl Desk {
    pub(crate) fn focus_active(&self) -> bool {
        self.focus_mode.open
            && self.page == "Show"
            && !self.project_home_visible()
            && !self.welcome.active()
    }
    pub(crate) fn toggle_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let entering = !self.focus_active();
        ensure!(
            !entering || !self.project().shows.is_empty(),
            "Select a project with shows first"
        );
        if self.page != "Show" {
            self.check_quick_edit(cx)?;
            self.check_scene_draft(cx)?;
            self.execute(Cmd::Page("Show"), w, cx)?;
            ensure!(self.page == "Show", "Finish editing before opening Focus");
        }
        self.panels_hidden = None;
        self.pane_drag = None;
        self.leave_project_home();
        self.drawer = "";
        self.order.clear_marks();
        self.marks = Default::default();
        self.focus_mode = Panel::default();
        if entering {
            // Start at the first entry for a new service. Preserve the live
            // operator's position and auto-advance if already presenting.
            if self.screen.position.is_none()
                && self.screen.advance.is_none()
                && !self.advance_on_end
                && (self.selection.show != 0 || self.selection.cue != 0)
            {
                self.execute(Cmd::Select(0), w, cx)?;
            }
            self.focus_mode.open = true;
            self.focus_mode.list.set_scroll_handler(cx.listener(
                |d, event: &ListScrollEvent, _, cx| {
                    let focus = &mut d.focus_mode;
                    if !focus.open {
                        return;
                    }
                    focus.last_scroll = Some(Instant::now());
                    let visible = focus.book.show_at(event.visible_range.start);
                    if focus.visible != visible {
                        focus.visible = visible;
                        cx.notify();
                    }
                },
            ));
        }
        self.reveal();
        Ok(())
    }
    pub(crate) fn sync_focus_mode(&mut self) {
        if !self.focus_mode.open {
            return;
        }
        if !self.focus_active() || self.marks.active() || self.project().shows.is_empty() {
            self.focus_mode = Panel::default();
            return;
        }
        let s = &self.selection;
        self.focus_mode.prepare(
            &s.project,
            self.prefs.mode,
            self.writer.revision(),
            s.show,
            s.cue,
        );
    }
    fn focus_click(
        &mut self,
        target: &Target,
        event: &ClickEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus_active() || !target.valid(self.project()) {
            self.status = "The project changed. Select a current slide.".into();
            cx.notify();
            return;
        }
        let mut m = event.modifiers();
        if let ClickEvent::Mouse(mouse) = event {
            m.control |= mouse.down.modifiers.control;
            m.platform |= mouse.down.modifiers.platform;
            m.shift |= mouse.down.modifiers.shift;
        }
        let pick = m.control || m.platform || m.shift || event.click_count() == 2;
        if !pick && (self.locked || self.project().shows[target.show].cues[target.cue].disabled) {
            self.status = if self.locked {
                "Output is locked"
            } else {
                "Slide is disabled"
            }
            .into();
            cx.notify();
            return;
        }
        if self.selection.show != target.show
            && let Err(e) = self.execute(Cmd::Select(target.show), w, cx)
        {
            self.status = e.to_string();
            self.sync(cx);
            return;
        }
        // The ordinary grid owns the click semantics, including Ctrl-select,
        // Shift-edit, output locking, cue actions and linked media.
        self.grid_click(target.cue, event, w, cx);
    }
}
