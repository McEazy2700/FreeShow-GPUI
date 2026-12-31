use super::*;
use std::time::Instant;

// The preview and two output windows share a drawing. Appending a point
// copies only the active stroke, never the completed point buffers.
type Stroke = (u32, Arc<Vec<(f32, f32)>>);
#[derive(Clone, Default)]
pub struct Screen {
    pub motion: Option<Arc<RenderImage>>,
    pub current: Option<Arc<Cue>>,
    pub next: Option<Arc<Cue>>,
    pub position: Option<(String, usize)>,
    pub overlay: String,
    pub hide_text: bool,
    pub hide_bg: bool,
    pub timer: Option<Instant>,
    pub advance: Option<Instant>,
    pub strokes: Arc<Vec<Stroke>>,
}
impl Screen {
    pub fn take(&mut self, s: &Show, index: usize) {
        self.current = Some(s.cues[index].clone());
        self.next = s.cues.iter().skip(index + 1).find(|c| !c.disabled).cloned();
        self.position = Some((s.key.clone(), index));
        self.hide_text = false;
        self.hide_bg = false;
        self.advance = match s.cues[index].delay {
            0 => None,
            v => Instant::now().checked_add(Duration::from_secs(v)),
        };
    }
    pub fn clock(&self) -> String {
        self.timer
            .map(|end| {
                let t = end
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .div_ceil(1000);
                format!("{:02}:{:02}", t / 60, t % 60)
            })
            .unwrap_or_default()
    }
    pub fn frame(&self, w: f32) -> Div {
        let mut d = render_slide(
            self.current.as_deref(),
            w,
            self.hide_text,
            self.hide_bg,
            self.motion.clone(),
        );
        if !self.overlay.is_empty() {
            d = d.child(
                div()
                    .absolute()
                    .bottom(px(w * 0.026))
                    .px(px(w * 0.025))
                    .py(px(w * 0.005))
                    .bg(rgba(0x000000cc))
                    .text_size(px(w * 0.036))
                    .line_height(px(w * 0.05))
                    .text_color(rgb(0xffffff))
                    .child(self.overlay.clone()),
            );
        }
        if self.timer.is_some() {
            d = d.child(
                div()
                    .absolute()
                    .top(px(w * 0.02))
                    .right(px(w * 0.02))
                    .px(px(w * 0.012))
                    .bg(rgba(0x000000cc))
                    .text_color(rgb(0xffffff))
                    .text_size(px(w * 0.045))
                    .line_height(px(w * 0.065))
                    .child(self.clock()),
            );
        }
        if !self.strokes.is_empty() {
            let strokes = self.strokes.clone();
            d = d.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, win, _| {
                        for (color, stroke) in strokes.iter() {
                            let mut builder = PathBuilder::stroke(px(w * 0.004));
                            for (i, &(x, y)) in stroke.iter().enumerate() {
                                let p = bounds.origin
                                    + point(bounds.size.width * x, bounds.size.height * y);
                                if i == 0 {
                                    builder.move_to(p)
                                } else {
                                    builder.line_to(p)
                                }
                            }
                            if let Ok(path) = builder.build() {
                                win.paint_path(path, rgb(*color));
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            );
        }
        d
    }
    pub fn stage(&self, w: f32) -> Div {
        let mut d = col()
            .w(px(w))
            .h(px(w * 9. / 16.))
            .overflow_hidden()
            .bg(rgb(0x050509))
            .p(px(w * 0.025))
            .justify_between()
            .text_color(rgb(0xfefefe));
        let header = format!(
            "{}      {}",
            chrono::Local::now().format("%H:%M:%S"),
            self.clock()
        );
        d = d.child(
            row()
                .justify_between()
                .text_size(px(w * 0.025))
                .line_height(px(w * 0.03))
                .text_color(rgb(0x70e6a0))
                .child(
                    self.current
                        .as_ref()
                        .map(|c| c.group.clone())
                        .unwrap_or_default(),
                )
                .child(header),
        );
        if let Some(c) = &self.current {
            let font = fit(&c.text, w, 0.24, 0.053);
            d = d
                .child(
                    div()
                        .text_size(px(font))
                        .line_height(px(font * 1.12))
                        .child(c.text.clone()),
                )
                .child(
                    div()
                        .text_size(px(w * 0.021))
                        .line_height(px(w * 0.026))
                        .text_color(rgb(0xffdc88))
                        .truncate()
                        .child(c.notes.clone()),
                );
        }
        if let Some(c) = &self.next {
            let font = fit(&c.text, w, 0.15, 0.03);
            d = d.child(
                div()
                    .border_t_1()
                    .border_color(rgb(0x51515a))
                    .text_size(px(font))
                    .line_height(px(font * 1.15))
                    .text_color(rgb(0xbbbdcb))
                    .child(format!("{}   {}", c.group, c.text)),
            );
        }
        d
    }
}
fn fit(text: &str, w: f32, h: f32, max: f32) -> f32 {
    let mut n = 0;
    let mut longest = 1.;
    for line in text.lines() {
        n += 1;
        let len: f32 = line
            .chars()
            .map(|c| {
                if c.is_ascii() {
                    if c.is_uppercase() { 0.73 } else { 0.56 }
                } else {
                    1.0
                }
            })
            .sum();
        longest = f32::max(longest, len);
    }
    (w * max.min(0.89 / longest).min(h / (n.max(1) as f32 * 1.18))).max(1.)
}
pub fn slide(c: Option<&Cue>, w: f32, hide_text: bool, hide_bg: bool) -> Div {
    render_slide(c, w, hide_text, hide_bg, None)
}
fn render_slide(
    c: Option<&Cue>,
    w: f32,
    hide_text: bool,
    hide_bg: bool,
    motion: Option<Arc<RenderImage>>,
) -> Div {
    let mut view = col()
        .relative()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .flex_none()
        .w(px(w))
        .h(px(w * 9. / 16.))
        .bg(rgb(0));
    let motion_active = motion.is_some();
    if let Some(frame) = motion
        && !hide_bg
    {
        view = view.child(
            img(frame)
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover),
        );
    }
    let Some(c) = c else { return view };
    if !hide_bg && !motion_active {
        view = view.bg(rgb(color(&c.bg, 0)));
        let image = c.image.as_ref().map(|p| img(p.clone())).or_else(|| {
            (c.bg == "night").then(|| {
                img(ImageSource::Resource(Resource::Embedded(
                    "night.jpg".into(),
                )))
            })
        });
        if let Some(im) = image {
            view = view
                .child(
                    im.absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .child(div().absolute().inset_0().bg(rgba(0x00000032)));
        }
    }
    let scale = w / 1920.;
    for layer in c.layers.iter() {
        let [x, y, width, height] = layer.bounds.map(|v| v * scale);
        let container = col()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .h(px(height))
            .overflow_hidden();
        if let Some(path) = &layer.image {
            if !hide_bg {
                view = view.child(
                    container.child(img(path.clone()).size_full().object_fit(ObjectFit::Contain)),
                );
            }
            continue;
        }
        if hide_text || layer.text.is_empty() {
            continue;
        }
        let font = fit(
            &layer.text,
            width,
            height / width,
            layer.size * scale / width,
        );
        let container = match layer.vertical.as_str() {
            "flex-start" | "start" => container.justify_start(),
            "flex-end" | "end" => container.justify_end(),
            _ => container.justify_center(),
        };
        let label = div()
            .w_full()
            .text_align(match layer.align.as_str() {
                "left" => TextAlign::Left,
                "right" => TextAlign::Right,
                _ => TextAlign::Center,
            })
            .text_color(rgb(layer.fg))
            .text_size(px(font))
            .line_height(px(font * 1.16))
            .when_some(layer.family.clone(), |d, f| d.font_family(f))
            .when(layer.bold, |d| d.font_weight(FontWeight::BOLD))
            .when(layer.italic, |d| d.italic())
            .child(layer.text.clone());
        view = view.child(container.child(label));
    }
    view
}
pub struct Output {
    pub scene: Screen,
    pub stage: bool,
    pub focus: FocusHandle,
}
impl Render for Output {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let view = window.viewport_size();
        let w = f32::from(view.width).min(f32::from(view.height) * 16. / 9.);
        col()
            .size_full()
            .bg(rgb(0))
            .track_focus(&self.focus)
            .items_center()
            .justify_center()
            .on_key_down(|ev, win, _| match ev.keystroke.key.as_str() {
                "escape" => win.remove_window(),
                "f11" | "f" => win.toggle_fullscreen(),
                _ => {}
            })
            .on_mouse_down(MouseButton::Left, |e, w, _| {
                if e.click_count == 2 {
                    w.toggle_fullscreen()
                }
            })
            .child(if self.stage {
                self.scene.stage(w)
            } else {
                self.scene.frame(w)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Screen, Show, fit};
    use serde_json::json;
    #[test]
    fn stage_skips_disabled_and_arms_each_timer_only_on_take() {
        let mut s = Show::new("Test", &[("A", "First"), ("B", "Skip"), ("C", "Next")]);
        s.order()[0]["nextTimer"] = json!(5);
        s.order()[1]["disabled"] = json!(true);
        s.compile().unwrap();
        let mut live = Screen::default();
        live.take(&s, 0);
        assert_eq!(live.next.as_ref().unwrap().text, "Next");
        assert!(live.advance.is_some());
        live.take(&s, 2);
        assert!(live.advance.is_none() && live.next.is_none());
    }
    #[test]
    fn fits_long_and_multiline_text() {
        let short = fit("One", 1920., 0.5, 0.05);
        assert!(fit(&"Text ".repeat(30), 1920., 0.5, 0.05) < short);
        assert!(fit(&"Title\n".repeat(20), 1920., 0.5, 0.05) < short);
        assert!(fit("", 1920., 0.5, 0.05).is_finite());
    }
}
