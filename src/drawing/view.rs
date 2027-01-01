use super::Tool::*;
use super::{
    Action, Board, Drawing, H, History, Picture, Pos, Spot, Tool, W, ellipse, load, store,
};
use crate::{Cmd, Desk, col, row, ui::button};
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use gpui_component::input::Input;
use std::{cell::Cell, rc::Rc};

const PALETTE: [u32; 9] = [
    0xffffff, 0xffcf51, 0xff305c, 0xff8737, 0x9e7bff, 0x63bbff, 0x4de6b3, 0x00a070, 0x090918,
];
const TOOLS: [(Tool, &str); 13] = [
    (Pen, "Pen"),
    (Marker, "Marker"),
    (Dots, "Dots"),
    (Line, "Line"),
    (Arrow, "Arrow"),
    (Rectangle, "Box"),
    (Ellipse, "Ellipse"),
    (Fill, "Fill"),
    (Eraser, "Eraser"),
    (Pointer, "Pointer"),
    (Focus, "Focus"),
    (Zoom, "Zoom"),
    (Particles, "Particles"),
];

fn pos(p: Point<Pixels>, b: Bounds<Pixels>) -> Pos {
    let local = p - b.origin;
    [
        (local.x / b.size.width).clamp(0., 1.) * W,
        (local.y / b.size.height).clamp(0., 1.) * H,
    ]
}

impl Board {
    pub fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let (library, error) = match load(&crate::home().join("drawings.json")) {
            Ok(library) => (library, None),
            Err(e) => (vec![], Some(format!("Cannot load drawings.json • {e}"))),
        };
        Self {
            tool: Pen,
            color: 0xff305c,
            width: 10,
            zoom: 200,
            opacity: None,
            history: History::default(),
            library,
            error,
            name: crate::field("", "Drawing name", 1, w, cx),
            deleting: None,
        }
    }
    fn persist(&mut self, drawings: Vec<Drawing>) -> Result<()> {
        ensure!(self.error.is_none(), "Fix drawings.json before saving");
        store(&crate::home().join("drawings.json"), &drawings)?;
        self.library = drawings;
        Ok(())
    }
    fn tools(&self, cx: &Context<Desk>) -> impl IntoElement {
        use super::Action::*;
        let btn = |label: &'static str, a| button(cx, "", label, Cmd::Sketch(a));
        let group = || row().w_full().flex_wrap().gap_1().flex_none();
        let heading = |txt: &'static str| {
            div()
                .flex_none()
                .text_color(rgb(0xff63b1))
                .font_weight(FontWeight::BOLD)
                .child(txt)
        };
        let mut list = col()
            .id("drawing-tools")
            .size_full()
            .overflow_y_scroll()
            .p_2()
            .gap_2()
            .bg(rgb(0x242832))
            .child(heading("Live drawing"))
            .child(group().children(TOOLS.map(|(tool, name)| {
                btn(name, Select(tool)).bg(rgb(if self.tool == tool {
                    0xb10f64
                } else {
                    0x343949
                }))
            })))
            .child(group().children(PALETTE.map(|color| {
                btn("", Color(color))
                    .size(px(20.))
                    .bg(rgb(color))
                    .when(color == self.color, |d| {
                        d.border_2().border_color(rgb(0xf0008c))
                    })
            })))
            .child(
                group()
                    .child(if self.tool == Zoom { "Zoom" } else { "Size" })
                    .child(btn("−", Width(-2)))
                    .child(if self.tool == Zoom {
                        format!("{}%", self.zoom)
                    } else {
                        format!("{} px", self.width)
                    })
                    .child(btn("+", Width(2)))
                    .child(btn(
                        if self.tool == Zoom { "+50%" } else { "+10" },
                        Width(10),
                    )),
            )
            .when(!matches!(self.tool, Zoom | Eraser), |d| {
                d.child(
                    group()
                        .child("Opacity")
                        .child(btn("−", Opacity(-10)))
                        .child(format!("{}%", self.tool.percent(self.opacity)))
                        .child(btn("+", Opacity(10))),
                )
            })
            .child(
                group()
                    .child(button(cx, "undo", "Undo", Cmd::Undo(false)))
                    .child(button(cx, "redo", "Redo", Cmd::Undo(true)))
                    .child(button(cx, "delete", "Clear", Cmd::Erase)),
            )
            .child(heading("Saved drawings"))
            .child(div().flex_none().child(Input::new(&self.name)))
            .child(
                group()
                    .child(button(cx, "save", "Save", Cmd::Sketch(Save)))
                    .child(btn("Export SVG", Export)),
            );
        if let Some(err) = &self.error {
            list = list.child(div().text_color(rgb(0xffcf51)).child(err.clone()));
        }
        for (i, d) in self.library.iter().enumerate().rev() {
            let line = if self.deleting == Some(i) {
                group()
                    .child(btn("Delete drawing", Delete(i)).bg(rgb(0x752737)))
                    .child(btn("Cancel", Cancel))
            } else {
                row()
                    .w_full()
                    .flex_none()
                    .child(
                        button(cx, "", d.name.clone(), Cmd::Sketch(Recall(i)))
                            .flex_1()
                            .min_w_0()
                            .justify_start(),
                    )
                    .child(button(cx, "delete", "", Cmd::Sketch(Delete(i))))
            };
            list = list.child(line.bg(rgb(0x343949)));
        }
        list
    }
}

impl Desk {
    pub fn draw_panel(&self, main: Div, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let stacked = width < 620.;
        let side = 266.;
        let max_width = if stacked { width } else { width - side };
        let max_height = if stacked { height * 0.55 } else { height };
        let cw = (max_width - 12.).min((max_height - 40.) * W / H).max(32.);
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let start = bounds.clone();
        let moving = bounds.clone();
        let release = bounds.clone();
        let area = self
            .screen
            .frame(cw, &self.fonts)
            .id("draw")
            .cursor_crosshair()
            .child(
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |d, ev: &MouseDownEvent, w, cx| {
                    w.focus(&d.focus);
                    let b = start.get();
                    if b.contains(&ev.position) {
                        d.draw_at(pos(ev.position, b), true, cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |d, ev: &MouseMoveEvent, _, cx| {
                if ev.pressed_button == Some(MouseButton::Left) {
                    d.draw_at(pos(ev.position, moving.get()), false, cx);
                } else {
                    d.finish_drawing(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |d, ev: &MouseUpEvent, _, cx| {
                    d.draw_at(pos(ev.position, release.get()), false, cx);
                    d.finish_drawing(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|d, _, _, cx| d.finish_drawing(cx)),
            );
        let hint = if self.locked {
            "Output locked"
        } else {
            match self.drawing.tool {
                Focus | Pointer | Zoom | Particles => "Hold and drag • Release to hide",
                Eraser => "Touch a stroke to remove it • Undo restores it",
                Fill => "Click to cover the slide • Undo to remove",
                _ => "Draw live • Save to reuse these annotations",
            }
        };
        main.when(!stacked, |d| d.flex_row())
            .child(
                col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .flex_1()
                    .overflow_hidden()
                    .child(area)
                    .child(div().text_color(rgb(0xbcbccc)).child(hint)),
            )
            .child(
                div()
                    .flex_none()
                    .when(stacked, |d| d.w_full().h(px(height * 0.45)))
                    .when(!stacked, |d| d.w(px(side)).h_full())
                    .child(self.drawing.tools(cx)),
            )
    }

    pub(crate) fn api_draw_zoom(
        &mut self,
        size: f32,
        x: f32,
        y: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.page == "Draw" || self.page == "Show",
            "Finish current task first"
        );
        ensure!(
            self.drawing.history.gesture.is_none(),
            "Local drawing in progress"
        );
        ensure!(
            self.screen.spot.as_ref().is_none_or(|s| s.tool == Zoom),
            "Local pointer in use"
        );
        if size == 100. {
            self.screen.spot = None;
            if self.drawing.tool == Zoom {
                self.drawing.tool = Focus;
            }
            return Ok(());
        }
        if self.page != "Draw" {
            self.execute(Cmd::Page("Draw"), w, cx)?;
        }
        self.drawing.zoom = size.round() as u16;
        self.drawing.tool = Zoom;
        self.screen.spot = Some(Spot {
            tool: Zoom,
            center: [W * (x / 100.), H * (y / 100.)],
            color: self.drawing.color,
            size,
            alpha: 255,
            trail: None,
        });
        Ok(())
    }

    pub fn drawing_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use super::Action::*;
        let board = &mut self.drawing;
        let deleting = board.deleting.take();
        self.screen.spot = None;
        board.history.gesture = None;
        match a {
            Select(t) => {
                board.tool = t;
                board.opacity = None;
            }
            Opacity(n) => {
                board.opacity =
                    Some((board.tool.percent(board.opacity) as i16 + n).clamp(10, 100) as u8)
            }
            Color(c) => board.color = c,
            Width(n) if board.tool == Zoom => {
                board.zoom = (board.zoom as i16 + n * 5).clamp(110, 400) as u16
            }
            Width(n) => board.width = (board.width as i16 + n).clamp(1, 128) as u16,
            Cancel => {}
            Save => {
                ensure!(
                    !self.screen.strokes.is_empty(),
                    "Draw something before saving"
                );
                let name = crate::value(&board.name, cx).trim().to_owned();
                ensure!(
                    !board.library.iter().any(|d| d.name == name),
                    "Use a different drawing name"
                );
                let mut diagrams = board.library.clone();
                diagrams.push(Drawing {
                    name,
                    strokes: self.screen.strokes.clone(),
                });
                board.persist(diagrams)?;
                board
                    .name
                    .update(cx, |input, cx| input.set_value("", w, cx));
                self.status = "Drawing saved".into();
            }
            Delete(i) => {
                ensure!(i < board.library.len(), "Drawing no longer exists");
                if deleting == Some(i) {
                    let mut diagrams = board.library.clone();
                    diagrams.remove(i);
                    board.persist(diagrams)?;
                } else {
                    board.deleting = Some(i);
                }
            }
            Recall(i) => {
                ensure!(!self.locked, "Unlock output first");
                let d = board
                    .library
                    .get(i)
                    .ok_or_else(|| anyhow::anyhow!("Drawing no longer exists"))?;
                board
                    .history
                    .replace(&mut self.screen.strokes, d.strokes.clone());
            }
            Export => {
                ensure!(
                    !self.screen.strokes.is_empty(),
                    "Draw something before exporting"
                );
                export(self.screen.strokes.clone(), cx);
            }
        }
        Ok(())
    }

    pub fn undo_drawing(&mut self, redo: bool) -> Result<()> {
        ensure!(!self.locked, "Unlock output first");
        self.screen.spot = None;
        self.drawing.history.travel(&mut self.screen.strokes, redo);
        Ok(())
    }
    pub fn clear_drawing(&mut self) {
        self.screen.spot = None;
        if !self.screen.strokes.is_empty() {
            self.drawing
                .history
                .replace(&mut self.screen.strokes, Picture::default());
        }
    }
    pub fn end_gesture(&mut self) {
        self.screen.spot = None;
        self.drawing.history.gesture = None;
        self.drawing.deleting = None;
    }
    fn finish_drawing(&mut self, cx: &mut Context<Self>) {
        self.drawing.history.gesture = None;
        if self.screen.spot.take().is_some() {
            self.sync_displays(cx);
            cx.notify();
        }
    }
    pub(super) fn draw_at(&mut self, p: Pos, start: bool, cx: &mut Context<Self>) {
        if self.locked || self.page != "Draw" || !p.iter().all(|v| v.is_finite()) {
            return;
        }
        let b = &mut self.drawing;
        let changed = if matches!(b.tool, Pointer | Focus | Zoom | Particles) {
            if !start && self.screen.spot.is_none() {
                return;
            }
            let mut spot = Spot {
                tool: b.tool,
                center: p,
                color: b.color,
                size: if b.tool == Zoom { b.zoom } else { b.width } as f32,
                alpha: b.tool.alpha(b.opacity),
                trail: if start {
                    None
                } else {
                    self.screen.spot.take().and_then(|s| s.trail)
                },
            };
            if b.tool == Particles {
                spot.add_particle(std::time::Instant::now());
            }
            self.screen.spot = Some(spot);
            true
        } else if start {
            if let Err(e) = b.history.begin(
                &mut self.screen.strokes,
                b.tool,
                b.color,
                b.width,
                b.opacity,
                p,
            ) {
                self.status = e.to_string();
                cx.notify();
                return;
            }
            true
        } else {
            b.history.drag(&mut self.screen.strokes, b.width, p)
        };
        if changed {
            // Remote text and media state do not change when drawing.
            self.sync_displays(cx);
            cx.notify();
        }
    }
}

fn export(image: Picture, cx: &mut Context<Desk>) {
    let rx = cx.prompt_for_new_path(
        &dirs::document_dir().unwrap_or_else(crate::home),
        Some("Drawing.svg"),
    );
    let exec = cx.background_executor().clone();
    cx.spawn(async move |this, cx| {
        let status = match rx.await {
            Ok(Ok(Some(mut path))) => {
                if path.extension().is_none() {
                    path.set_extension("svg");
                }
                exec.spawn(async move { crate::show::save(&path, super::svg(&image).as_bytes()) })
                    .await
                    .map_or_else(|e| e.to_string(), |_| "Drawing exported".into())
            }
            Ok(Err(e)) => e.to_string(),
            _ => return,
        };
        let _ = this.update(cx, |d, cx| {
            d.status = status;
            cx.notify();
        });
    })
    .detach();
}

pub fn paint(image: Picture, spot: Option<Spot>) -> impl IntoElement {
    use super::Ink;
    canvas(
        |_, _, _| {},
        move |bounds, _, win, _| {
            let scale = f32::from(bounds.size.width) / W;
            let at = |[x, y]: Pos| {
                bounds.origin + point(px(x * scale), px(y * f32::from(bounds.size.height) / H))
            };
            let path = |b: &mut PathBuilder, points: &[Pos]| {
                b.move_to(at(points[0]));
                for &p in &points[1..] {
                    b.line_to(at(p));
                }
            };
            for s in image.iter() {
                let width = (s.thickness() * scale).max(0.6);
                let color = rgba((s.color << 8) | s.alpha() as u32);
                s.ink(|ink| match ink {
                    Ink::Tint => win.paint_quad(fill(bounds, color)),
                    Ink::Dot(p) => {
                        let r = px(width / 2.);
                        let b = Bounds::new(at(p) - point(r, r), size(px(width), px(width)));
                        win.paint_quad(fill(b, color).corner_radii(r));
                    }
                    Ink::Path(points) => {
                        let mut b = PathBuilder::stroke(px(width));
                        path(&mut b, points);
                        if let Ok(shape) = b.build() {
                            win.paint_path(shape, color);
                        }
                    }
                });
            }
            if let Some(s) = spot {
                if let Some(trail) = &s.trail {
                    let now = std::time::Instant::now();
                    for &(born, p) in trail.iter() {
                        let age = now.duration_since(born).as_secs_f32() * 2.;
                        if age >= 1. {
                            continue;
                        }
                        let r = px(((s.size + 10.) * (1. + age) * scale).max(0.5));
                        let b = Bounds::new(at(p) - point(r, r), size(r * 2., r * 2.));
                        let color = rgba((s.color << 8) | ((1. - age) * s.alpha as f32) as u32);
                        win.paint_quad(fill(b, color).corner_radii(r));
                    }
                    if trail
                        .last()
                        .is_some_and(|(born, _)| now.duration_since(*born).as_millis() < 500)
                    {
                        win.request_animation_frame();
                    }
                    return;
                }
                let [x, y] = s.center;
                let focus = s.tool == Focus;
                let r = if focus {
                    100. + s.size * 5.
                } else {
                    20. + s.size * 3.
                };
                let circle = ellipse([x - r, y - r], [x + r, y + r]);
                let mut b = if focus {
                    PathBuilder::fill()
                } else {
                    PathBuilder::stroke(px((5. * scale).max(1.)))
                };
                if focus {
                    // GPUI uses even-odd fill. The inner circular contour cuts a hole.
                    path(&mut b, &[[0., 0.], [W, 0.], [W, H], [0., H]]);
                    b.close();
                }
                path(&mut b, &circle);
                b.close();
                if let Ok(shape) = b.build() {
                    win.paint_path(
                        shape,
                        if focus {
                            rgba(s.alpha as u32)
                        } else {
                            rgba((s.color << 8) | s.alpha as u32)
                        },
                    );
                }
            }
        },
    )
    .absolute()
    .size_full()
}
