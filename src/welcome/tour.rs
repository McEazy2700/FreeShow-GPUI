//! Native, read-only walkthrough. Only the operator render tree projects
//! alternative pane contents. Never dispatch a desk command to run a step.
use super::{Welcome, locale, selected};
use crate::{Desk, col, row};
use gpui::{
    Bounds, Context, Div, FontWeight, KeyDownEvent, Pixels, SharedString, Stateful, Window, canvas,
    div, fill, point, prelude::*, px, rgb, rgba, size,
};
use std::{cell::Cell, collections::HashMap, rc::Rc, sync::OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Intro,
    Projects,
    ProjectAdd,
    Order,
    Drawer,
    Search,
    Categories,
    Add,
    Paste,
    Slides,
    Media,
    Preview,
    Output,
    Clear,
    Edit,
    End,
}
use Step::*;
const STEPS: [Step; 16] = [
    Intro, Projects, ProjectAdd, Order, Drawer, Search, Categories, Add, Paste, Slides, Media,
    Preview, Output, Clear, Edit, End,
];

#[derive(serde::Deserialize)]
struct Words {
    skip: String,
    titles: [String; STEPS.len()],
    body: [String; STEPS.len()],
}
fn pack(index: usize) -> &'static Words {
    static WORDS: OnceLock<HashMap<String, Words>> = OnceLock::new();
    let packs = WORDS.get_or_init(|| {
        serde_json::from_str(include_str!("tour.json")).expect("bundled guide messages")
    });
    locale::choices()
        .get(index)
        .and_then(|(key, _)| packs.get(key))
        .unwrap_or(&packs["en"])
}
pub(super) fn title(i: usize) -> String {
    pack(i).titles[0].clone()
}

#[derive(Default)]
pub(super) struct Tour {
    index: usize,
    measured: Rc<Cell<Option<Rect>>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Nav {
    Next,
    Back,
    Close,
    First,
    Last,
}
impl Nav {
    fn key(k: &str) -> Option<Self> {
        match k {
            "escape" => Some(Self::Close),
            "left" | "backspace" => Some(Self::Back),
            "right" | "space" | "enter" | "return" => Some(Self::Next),
            "home" => Some(Self::First),
            "end" => Some(Self::Last),
            _ => None,
        }
    }
}
impl Tour {
    fn page(&self) -> Step {
        STEPS[self.index]
    }
    fn description(&self, words: &Words, english: bool) -> String {
        // Replace web lookup and desktop drag-and-drop advice with the
        // matching native workflow. Retain the actual local control names.
        let tr = locale::tr;
        match (self.page(),english) {
            (Categories,true)=>"Open Organize to group shows into categories. All shows opens the library. Drag a library entry into the project list to add it.".into(),
            (Paste,true)=>"Choose File → New show from text… to paste content, preview the slides and create the show.".into(),
            (Slides,true)=>"After the tour, click a slide to present it. Use the arrow keys to move through the show. Shift-click to edit without presenting.".into(),
            (Media,true)=>"Open Media to choose a background. The Audio tab controls music, and Overlays adds another layer above the slide.".into(),
            (Categories,_)=>format!("{} → {}   ·   {} → Organize", tr("Shows"),tr("All shows"),tr("Shows")),
            (Paste,_)=>format!("{} → New show from text… → {} → {}",tr("File"),tr("Preview"),tr("New show")),
            (Slides,_)=>format!("{}   ·   ← {}   ·   → {}   ·   Shift + {} → {}",tr("Start show"),tr("Previous slide"),tr("Next slide"),tr("Slide"),tr("Edit")),
            (Media,_)=>format!("{} → {}   ·   {}   ·   {}",tr("Media"),tr("Background media"),tr("Audio"),tr("Overlays")),
            _=>words.body[self.index].clone()
        }
    }
}
impl Welcome {
    pub(crate) fn end_guide(&mut self) {
        self.1 = None;
    }
    fn step(&self) -> Option<Step> {
        self.1.as_ref().map(Tour::page)
    }
    fn navigate(&mut self, nav: Nav) {
        let Some(guide) = &mut self.1 else { return };
        let n = match nav {
            Nav::Next => guide.index + 1,
            Nav::Back => guide.index.checked_sub(1).unwrap_or(STEPS.len()),
            Nav::Close => STEPS.len(),
            Nav::First => 0,
            Nav::Last => STEPS.len() - 1,
        };
        if n >= STEPS.len() {
            self.end_guide()
        } else {
            guide.index = n;
            guide.measured = Default::default()
        }
    }
    pub(crate) fn guide_page(&self, page: &'static str) -> &'static str {
        if self.1.is_some() { "Show" } else { page }
    }
    pub(crate) fn guide_menu(&self, menu: &'static str) -> &'static str {
        match self.step() {
            Some(Paste) => "File",
            Some(_) => "",
            None => menu,
        }
    }
    pub(crate) fn guide_projects(&self) -> bool {
        matches!(self.step(), Some(Projects | ProjectAdd))
    }
    pub(crate) fn guide_drawer(&self, drawer: &'static str) -> &'static str {
        match self.step() {
            Some(Drawer | Search | Categories) => "Shows",
            Some(_) => "",
            None => drawer,
        }
    }
}

// Read GPUI's actual child bounds for localized or variable-sized buttons.
#[derive(Clone, Copy)]
pub(crate) enum Track {
    Top,
    Preview(bool),
    Tabs,
    Tools,
}
type Rect = [f32; 4];
fn bounds(b: &Bounds<Pixels>) -> Rect {
    [
        b.origin.x.into(),
        b.origin.y.into(),
        b.size.width.into(),
        b.size.height.into(),
    ]
}
impl Welcome {
    pub(crate) fn guide_track(&self, node: Div, track: Track) -> Div {
        let Some(guide) = &self.1 else { return node };
        let step = guide.page();
        let measured = guide.measured.clone();
        node.on_children_prepainted(move |children, _, _| {
            let (first, last) = match (track, step) {
                (Track::Top, Edit) => (3, 3),
                (Track::Tabs, Media) => (1, 1),
                (Track::Tabs, Search) if children.len() >= 15 => (13, 13),
                (Track::Tools, Search) if children.len() >= 7 => {
                    (children.len() - 2, children.len() - 2)
                }
                (Track::Preview(_), Preview) => (0, 0),
                (Track::Preview(scenes), Clear) => {
                    let i = 2 + usize::from(scenes);
                    (i, i + 1)
                }
                _ => return,
            };
            if matches!(track, Track::Tools)
                && children
                    .get(first)
                    .is_none_or(|b| f32::from(b.size.width) < 150.)
            {
                return;
            }
            if let (Some(a), Some(b)) = (children.get(first), children.get(last)) {
                let [x, y, w, h] = bounds(a);
                let [bx, by, bw, bh] = bounds(b);
                measured.set(Some([x, y, (bx + bw - x).max(w), (by + bh - y).max(h)]));
            }
        })
    }
}

fn target(step: Step, w: f32, h: f32, [left, right, tray]: [f32; 3]) -> Rect {
    match step {
        Intro | End => [0.; 4],
        Projects | Order => [0., 80., left, h - 120.],
        ProjectAdd | Add => [left - 35., 80., 35., 31.],
        Drawer => [0., h - tray, w, tray],
        Categories => [0., h - tray + 40., w, 42.],
        Search => [0., h - tray, w, 82.],
        Paste => [0., 86., 250., 30.],
        Slides => [left, 80., w - left - right, h - 120.],
        Media => [0., h - 40., w.min(260.), 40.],
        Preview | Clear => [w - right, 80., right, right * 9. / 16. + 90.],
        Output => [w - 58., 26., 58., 54.],
        Edit => [w / 2. - 185., 26., 140., 54.],
    }
}
fn valid([x, y, width, height]: Rect, w: f32, h: f32) -> bool {
    x >= 0. && y >= 0. && width > 1. && height > 1. && x + width <= w + 1. && y + height <= h + 1.
}
fn shade([x, y, width, height]: Rect, w: f32, h: f32) -> [Rect; 4] {
    [
        [0., 0., w, y],
        [0., y, x, height],
        [x + width, y, (w - x - width).max(0.), height],
        [0., y + height, w, (h - y - height).max(0.)],
    ]
}
fn control(cx: &Context<Desk>, n: Nav, label: String) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("guide-{n:?}")))
        .h(px(38.))
        .px_3()
        .rounded_md()
        .cursor_pointer()
        .justify_center()
        .bg(rgb(if n == Nav::Next { 0xab166c } else { 0x343b49 }))
        .hover(|s| s.bg(rgb(0x624562)))
        .child(label)
        .on_click(cx.listener(move |d, _, _, cx| {
            cx.stop_propagation();
            d.welcome.navigate(n);
            cx.notify()
        }))
}
impl Desk {
    pub(crate) fn guide_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        row()
            .id("guide-launch")
            .h(px(32.))
            .px_3()
            .flex_none()
            .justify_center()
            .rounded_md()
            .bg(rgb(0x363d4c))
            .hover(|s| s.bg(rgb(0x4b5264)))
            .cursor_pointer()
            .child(title(selected()))
            .on_click(cx.listener(|d, _, w, cx| d.begin_guide(w, cx)))
    }
    fn begin_guide(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.welcome.active() && self.page == "Help" {
            self.welcome.1 = Some(Tour::default());
            w.focus(&self.focus);
            cx.notify();
        }
    }
    fn guide_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        w.prevent_default();
        let m = e.keystroke.modifiers;
        if e.is_held || m.control || m.alt || m.platform {
            return;
        }
        if let Some(action) = Nav::key(&e.keystroke.key) {
            self.welcome.navigate(action);
            cx.notify();
        }
    }
    pub(super) fn guide_view(&self, root: Div, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let Some(guide) = &self.welcome.1 else {
            return root;
        };
        let step = guide.page();
        let lang = selected();
        let words = pack(lang);
        let fallback = target(step, width, height, self.prefs.panes.layout(width, height));
        let focus = guide.measured.clone();
        focus.set(None);
        let dim = canvas(
            |_, _, _| (),
            move |rect, _, w, _| {
                let [_, _, ww, hh] = bounds(&rect);
                let [x, y, sw, sh] = focus
                    .get()
                    .filter(|r| valid(*r, ww, hh))
                    .unwrap_or(fallback);
                let mut paint = |[x, y, l, t]: Rect, color: u32| {
                    if l > 0. && t > 0. {
                        w.paint_quad(fill(
                            Bounds::new(rect.origin + point(px(x), px(y)), size(px(l), px(t))),
                            rgba(color),
                        ))
                    }
                };
                for region in shade([x, y, sw, sh], ww, hh) {
                    paint(region, 0x04060cc0)
                }
                if sw > 0. && sh > 0. {
                    for edge in [
                        [x, y, sw, 2.],
                        [x, y + sh - 2., sw, 2.],
                        [x, y, 2., sh],
                        [x + sw - 2., y, 2., sh],
                    ] {
                        paint(edge, 0xf0008cff)
                    }
                }
            },
        )
        .absolute()
        .inset_0();
        let cw = (width * 0.53).clamp(428., 660.).min(width - 40.);
        let (x, y) = match step {
            Intro | End => ((width - cw) / 2., height * 0.36),
            Projects | ProjectAdd | Order | Add | Paste => (width - cw - 20., 104.),
            Preview | Clear | Output => (20., 112.),
            Slides => (20., height - 217.),
            _ => (20., 105.),
        };
        let card = col()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(cw))
            .p_4()
            .bg(rgba(0x090910f2))
            .rounded_md()
            .shadow_lg()
            .gap_2()
            .child(
                row()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(23.))
                            .line_height(px(29.))
                            .font_weight(FontWeight::BOLD)
                            .child(words.titles[guide.index].clone()),
                    )
                    .child(div().text_color(rgb(0xff7ec5)).child(format!(
                        "{} / {}",
                        guide.index + 1,
                        STEPS.len()
                    ))),
            )
            .child(
                div()
                    .text_size(px(17.))
                    .line_height(px(21.))
                    .child(guide.description(words, locale::choices()[lang].0.starts_with("en"))),
            );
        let actions = row()
            .absolute()
            .right(px(20.))
            .bottom(px(20.))
            .p_2()
            .gap_2()
            .rounded_md()
            .bg(rgba(0x090910f2))
            .when(step != End, |r| {
                r.child(control(cx, Nav::Close, words.skip.clone()))
            })
            .when(step != Intro, |r| {
                r.child(control(
                    cx,
                    Nav::Back,
                    format!("← {}", locale::tr("Previous")),
                ))
            })
            .child(control(
                cx,
                Nav::Next,
                if step == End {
                    format!("✓ {}", locale::tr("Done"))
                } else {
                    format!("{} →", locale::tr("Next"))
                },
            ));
        let screen = div()
            .absolute()
            .inset_0()
            .occlude()
            .id("guide-screen")
            .text_color(rgb(0xf0f0ff))
            .font_family(self.themes.family())
            .text_size(px(15.))
            .child(dim)
            .child(card)
            .child(actions)
            .on_click(cx.listener(|d, _, _, cx| {
                cx.stop_propagation();
                d.welcome.navigate(Nav::Next);
                cx.notify()
            }));
        div()
            .relative()
            .size_full()
            .capture_key_down(cx.listener(Self::guide_key))
            .child(root)
            .child(screen)
    }
}

#[cfg(test)]
mod tests;
