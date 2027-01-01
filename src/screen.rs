use super::*;
use crate::transition::{Pose, Take as Change};
use std::time::Instant;

// The preview and all output windows share a drawing. Appending a point
// copies only the active stroke, never the completed point buffers.
use crate::drawing::Stroke;
use crate::styles::Canvas as OutputCanvas;
#[derive(Clone, Default)]
pub struct Screen {
    pub(crate) usage: Option<Arc<crate::usage::Ticket>>,
    pub(crate) effect: Option<crate::effects::Running>,
    pub dynamic: Option<Arc<crate::dynamic::Source>>,
    stage_labels: Arc<std::sync::OnceLock<[Layer; 3]>>,
    pub(crate) previous: Option<Arc<Cue>>,
    pub(crate) scripture: bool,
    pub(crate) previous_scripture: bool,
    pub(crate) canvas: OutputCanvas,
    pub(crate) change: Option<Change>,
    pub(crate) item_visibility: Option<crate::animation::Visibility>,
    pub(crate) slide_animation: Option<crate::timeline::Live>,
    pub(crate) expiry: Option<Arc<crate::animation::Expiry>>,
    item_clock: Option<Instant>,
    previous_clock: Option<Instant>,
    was_hidden: [bool; 2],
    pub motion: Option<Arc<RenderImage>>,
    pub camera_item: Option<Arc<RenderImage>>,
    pub(crate) video_items: crate::video_item::Frames,
    pub(crate) old_video_items: crate::video_item::Frames,
    pub current: Option<Arc<Cue>>,
    pub reveal: Option<crate::reveal::Reveal>,
    pub next: Option<Arc<Cue>>,
    pub position: Option<(String, usize)>,
    pub scenes: crate::scenes::Bus,
    pub overlay: String,
    pub overlay_layers: crate::overlays::Stack,
    pub hide_text: bool,
    pub hide_bg: bool,
    pub timer: Option<Instant>,
    pub named_timer: Option<crate::planning::LiveTimer>,
    pub advance: Option<Instant>,
    pub strokes: Arc<Vec<Stroke>>,
    pub spot: Option<crate::drawing::Spot>,
}
impl Screen {
    pub fn take(&mut self, s: &Show, index: usize) {
        self.take_styled(s, index, Default::default());
    }
    pub(crate) fn take_live(
        &mut self,
        s: &Show,
        index: usize,
        timeline: &crate::timeline::Sequencer,
    ) {
        self.take_styled(s, index, timeline.defaults);
    }
    pub(crate) fn take_styled(
        &mut self,
        s: &Show,
        index: usize,
        defaults: crate::timeline::Defaults,
    ) {
        self.stage_labels = Default::default();
        self.usage = None;
        self.dynamic = None;
        let next = &s.cues[index];
        let same = self
            .position
            .as_ref()
            .is_some_and(|(key, i)| key == &s.key && *i == index)
            && self.current.as_ref().is_some_and(|c| c.id == next.id);
        self.item_visibility = None;
        self.previous_clock = self.item_clock;
        if !same {
            self.item_clock = Some(Instant::now());
        }
        self.previous = self.current.take().filter(|_| !same);
        // Freeze only the frame that was actually visible on this take.
        self.old_video_items = if same {
            Default::default()
        } else {
            std::mem::take(&mut self.video_items)
        };
        self.previous_scripture = self.scripture;
        self.scripture = s.data["origin"] == "scripture";
        self.was_hidden = [self.hide_text, self.hide_bg];
        let between = self.previous.is_some();
        self.change =
            (!same && (between || next.layers.iter().any(|l| l.timing.is_some()))).then(|| {
                let [mut text, media] = crate::transition::for_take(s, next, defaults.transitions);
                if !between {
                    text.kind = "none";
                }
                let end = |cue: &Cue, enter| {
                    cue.layers
                        .iter()
                        .filter_map(|l| l.timing.as_ref())
                        .map(|timing| timing.end(text, enter, between))
                        .max()
                        .unwrap_or(0)
                };
                let item_end =
                    end(next, true).max(self.previous.as_deref().map_or(0, |old| end(old, false)));
                Change {
                    start: Instant::now(),
                    text,
                    media,
                    item_end,
                    between,
                    prior_ms: self.change.map_or(u32::MAX, |c| c.elapsed()),
                }
            });
        self.reveal = crate::reveal::Reveal::start(next);
        self.current = Some(
            self.reveal
                .as_ref()
                .map_or_else(|| next.clone(), |r| r.visible()),
        );
        self.slide_animation = crate::timeline::Live::new(
            &s.data["slides"][&next.id]["timeline"],
            defaults.speed,
            Instant::now(),
        );
        self.sync_durations(true, Instant::now());
        self.restore_slide_keys();
        self.next = s.cues.iter().skip(index + 1).find(|c| !c.disabled).cloned();
        self.position = Some((s.key.clone(), index));
        self.hide_text = false;
        self.hide_bg = false;
        self.advance = match s.cues[index].delay {
            0 => None,
            v => Instant::now().checked_add(Duration::from_secs(v)),
        };
    }
    pub fn resolve(&mut self, current: Arc<Cue>, next: Option<Arc<Cue>>) {
        let old = self.reveal.as_ref().map(|r| r.progress().0).unwrap_or(0);
        self.reveal = crate::reveal::Reveal::start(&current);
        self.current = Some(if let Some(r) = self.reveal.as_mut() {
            r.move_by(old as i32);
            r.visible()
        } else {
            current
        });
        self.next = next;
        self.sync_durations(false, Instant::now());
        self.restore_slide_keys();
        self.stage_labels = Default::default();
    }
    pub fn step_reveal(&mut self, direction: i32) -> bool {
        let Some(reveal) = self.reveal.as_mut() else {
            return false;
        };
        if !reveal.move_by(direction) {
            return false;
        }
        self.current = Some(reveal.visible());
        self.sync_durations(false, Instant::now());
        self.restore_slide_keys();
        self.stage_labels = Default::default();
        self.change = None;
        self.previous = None;
        self.old_video_items = Default::default();
        true
    }
    pub fn clock(&self) -> String {
        if let Some(t) = &self.named_timer {
            return t.label.clone();
        }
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
    fn in_motion(&self, change: Change) -> bool {
        let ms = change.elapsed();
        if ms < change.text.total().max(change.media.total()) {
            return true;
        }
        [(&self.current, true), (&self.previous, false)]
            .iter()
            .any(|(cue, enter)| {
                cue.as_ref().is_some_and(|c| {
                    c.layers
                        .iter()
                        .filter_map(|l| l.timing.as_ref())
                        .any(|t| t.changing(change.text, ms, *enter, change.between))
                })
            })
    }
    // The ordinary operator tick wakes delayed transitions. Idle waits should
    // not redraw a full projector at the display refresh rate.
    pub fn pulse(&mut self) -> bool {
        let now = Instant::now();
        let expired = self.expire_items(now);
        if expired {
            self.stage_labels = Default::default();
        }
        expired | self.slide_pulse(now) | self.transition_pulse()
    }
    fn transition_pulse(&mut self) -> bool {
        if self
            .effect
            .as_ref()
            .is_some_and(|fx| fx.expired(Instant::now()))
        {
            self.effect = None;
            return true;
        }
        if let Some(v) = self.item_visibility {
            if !v.change.active() {
                self.item_visibility = None;
                return true;
            }
            return self.visibility_changing();
        }
        let Some(change) = self.change else {
            return false;
        };
        if !change.active() {
            self.change = None;
            self.previous = None;
            self.old_video_items = Default::default();
            return true;
        }
        change.item_end > 0 && self.in_motion(change)
    }
    pub fn animate(&self, w: &Window) {
        if self
            .effect
            .as_ref()
            .is_some_and(crate::effects::Running::animating)
            || self.visibility_changing()
            || self.overlay_layers.moving()
            || self.change.is_some_and(|c| c.active() && self.in_motion(c))
        {
            w.request_animation_frame();
        }
    }
    fn compose(&self, w: f32, fonts: &WindowTextSystem) -> Div {
        let canvas = self.canvas;
        if let Some(v) = self.item_visibility.filter(|v| v.change.active())
            && let Some(c) = &self.current
        {
            let base = render_slide(
                Some(c),
                w,
                true,
                self.hide_bg,
                self.motion.clone(),
                self.camera_item.as_ref(),
                Some(&self.video_items),
                fonts,
                Some(&self.overlay_layers),
                self.effect.as_ref(),
                canvas,
                self.item_clock,
            );
            return base.child(items(
                c,
                w,
                canvas,
                false,
                true,
                fonts,
                Some((v.change, v.change.elapsed(), v.enter)),
                self.item_clock,
            ));
        }
        let Some((change, new)) = self
            .change
            .filter(|c| c.active())
            .and_then(|c| Some((c, self.current.as_deref()?)))
        else {
            return render_slide(
                self.current.as_deref(),
                w,
                self.hide_text,
                self.hide_bg,
                self.motion.clone(),
                self.camera_item.as_ref(),
                Some(&self.video_items),
                fonts,
                Some(&self.overlay_layers),
                self.effect.as_ref(),
                canvas,
                self.item_clock,
            );
        };
        let old = self.previous.as_deref().unwrap_or(new);
        let ms = change.elapsed();
        let mut view = frame_base(w, canvas);
        if !self.hide_bg {
            if let Some(frame) = self.motion.as_ref() {
                view = view.child(motion_background(frame.clone(), canvas));
            } else if old.bg == new.bg
                && old.image == new.image
                && old.adjustment == new.adjustment
                && !self.was_hidden[1]
            {
                view = view.child(background(new, w, canvas));
            } else {
                let (out, incoming) = change.media.poses(ms);
                if let Some(mut pose) = out
                    && !self.was_hidden[1]
                {
                    // Draw a dissolve over the opaque outgoing background, avoiding a dip to black.
                    if matches!(change.media.kind, "fade" | "crossfade") && change.media.offset == 0
                    {
                        pose.opacity = 1.;
                    }
                    view = view.child(place(w, canvas, pose, |size| background(old, size, canvas)));
                }
                if let Some(pose) = incoming {
                    view = view.child(place(w, canvas, pose, |size| background(new, size, canvas)));
                }
            }
        }
        if let Some(e) = &self.effect {
            view = e.draw(view, true);
        }
        view = self.overlay_layers.draw(view, true, w, canvas, fonts);
        if change.between {
            view = view.child(items_with_media(
                old,
                w,
                canvas,
                self.hide_text || self.was_hidden[0],
                self.hide_bg || self.was_hidden[1],
                fonts,
                Some((change, ms, false)),
                self.previous_clock,
                None,
                Some(&self.old_video_items),
            ));
        }
        view = view.child(items_with_media(
            new,
            w,
            canvas,
            self.hide_text,
            self.hide_bg,
            fonts,
            Some((change, ms, true)),
            self.item_clock,
            self.camera_item.as_ref(),
            Some(&self.video_items),
        ));
        view
    }
    pub fn frame(&self, w: f32, fonts: &WindowTextSystem) -> Div {
        if let Some((zoom, left, top)) = self.spot.as_ref().and_then(|s| s.zoom(w)) {
            // Render once at display resolution, keeping the pointer's anchor fixed.
            let mut expanded = self.clone();
            expanded.spot = None;
            return frame_base(w, self.canvas).child(
                expanded
                    .frame(zoom, fonts)
                    .absolute()
                    .left(px(left))
                    .top(px(top * self.canvas.y_factor())),
            );
        }
        let mut d = self.compose(w, fonts);
        if let Some(e) = &self.effect {
            d = e.draw(d, false);
        }
        d = self.overlay_layers.draw(d, false, w, self.canvas, fonts);
        if self.overlay_layers.empty() && !self.overlay.is_empty() {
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
        if self.timer.is_some() || self.named_timer.is_some() {
            d = d.child(
                div()
                    .absolute()
                    .top(px(w * 0.02))
                    .right(px(w * 0.02))
                    .px(px(w * 0.012))
                    .bg(rgba(0x000000cc))
                    .text_color(rgb(self.named_timer.as_ref().map_or(0xffffff, |t| t.color)))
                    .text_size(px(w * 0.045))
                    .line_height(px(w * 0.065))
                    .child(self.clock())
                    .when_some(
                        self.named_timer.as_ref().and_then(|t| t.progress),
                        |b, v| {
                            b.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .bottom_0()
                                    .h(px((w * 0.004).max(1.)))
                                    .w(relative(v))
                                    .bg(rgb(self
                                        .named_timer
                                        .as_ref()
                                        .map_or(0xffffff, |t| t.color))),
                            )
                        },
                    ),
            );
        }
        if !self.strokes.is_empty() || self.spot.is_some() {
            d = d.child(crate::drawing::paint(
                self.strokes.clone(),
                self.spot.clone(),
            ));
        }
        d
    }
    fn labels(&self) -> &[Layer; 3] {
        self.stage_labels.get_or_init(|| {
            let build = |text: String, fg: u32, height: f32, size: f32| {
                let mut l = Layer::blank(0);
                l.text = text;
                l.bold = false;
                l.fg = fg;
                l.size = size;
                l.bounds = [0., 0., 1820., height];
                l.rich = crate::rich::Rich::plain(&l);
                l
            };
            let current = self.current.as_deref();
            let next = self.next.as_deref();
            [
                build(
                    current.map(|c| c.text.to_string()).unwrap_or_default(),
                    0xfefefe,
                    452.,
                    101.,
                ),
                build(
                    current.map(|c| c.notes.to_string()).unwrap_or_default(),
                    0xffdc88,
                    116.,
                    42.,
                ),
                build(
                    next.map(|c| format!("{}   {}", c.group, c.text))
                        .unwrap_or_default(),
                    0xbbbdcb,
                    280.,
                    58.,
                ),
            ]
        })
    }
    pub fn stage(&self, w: f32, fonts: &WindowTextSystem) -> Div {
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
            chrono::Local::now().format(crate::welcome::clock::pattern(true)),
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
        for (i, l) in self.labels().iter().enumerate() {
            if (i < 2 && self.current.is_none()) || (i == 2 && self.next.is_none()) {
                continue;
            }
            let source = match i {
                0 => self.current.as_deref(),
                2 => self.next.as_deref(),
                _ => None,
            };
            if let Some(sheet) = crate::chords::standard(source, l, w, fonts) {
                d = d.child(sheet.when(i == 2, |d| d.border_t_1().border_color(rgb(0x51515a))));
                continue;
            }
            let (size, label) = l.rich.label(l, fonts);
            let scaled = (size * w / 1920.).max(1.);
            d = d.child(
                div()
                    .w_full()
                    .text_size(px(scaled))
                    .line_height(px(scaled * 1.15))
                    .when(i == 2, |d| d.border_t_1().border_color(rgb(0x51515a)))
                    .child(label),
            );
        }
        d
    }
}
pub fn slide(
    c: Option<&Cue>,
    w: f32,
    hide_text: bool,
    hide_bg: bool,
    fonts: &WindowTextSystem,
) -> Div {
    render_slide(
        c,
        w,
        hide_text,
        hide_bg,
        None,
        None,
        None,
        fonts,
        None,
        None,
        OutputCanvas::default(),
        None,
    )
}
fn render_slide(
    c: Option<&Cue>,
    w: f32,
    hide_text: bool,
    hide_bg: bool,
    motion: Option<Arc<RenderImage>>,
    camera: Option<&Arc<RenderImage>>,
    videos: Option<&crate::video_item::Frames>,
    fonts: &WindowTextSystem,
    overlays: Option<&crate::overlays::Stack>,
    effect: Option<&crate::effects::Running>,
    canvas: OutputCanvas,
    clock: Option<Instant>,
) -> Div {
    let mut view = frame_base(w, canvas);
    if !hide_bg {
        if let Some(frame) = motion {
            view = view.child(motion_background(frame, canvas));
        } else if let Some(c) = c {
            view = view.child(background(c, w, canvas));
        }
    }
    if let Some(e) = effect {
        view = e.draw(view, true);
    }
    if let Some(overlays) = overlays {
        view = overlays.draw(view, true, w, canvas, fonts);
    }
    if let Some(c) = c {
        view = view.child(items_with_media(
            c, w, canvas, hide_text, hide_bg, fonts, None, clock, camera, videos,
        ));
    }
    view
}
fn frame_base(w: f32, canvas: OutputCanvas) -> Div {
    col()
        .relative()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .flex_none()
        .w(px(w))
        .h(px(canvas.height(w)))
        .bg(rgb(canvas.bg.unwrap_or(0)))
}
fn place(w: f32, canvas: OutputCanvas, pose: Pose, render: impl Fn(f32) -> Div) -> Div {
    let offset = (1. - pose.scale) * 0.5;
    let layer = |x: f32, y: f32, opacity: f32| {
        render(w * pose.scale)
            .left(px(w * (pose.left + offset) + x))
            .top(px(canvas.height(w) * (pose.top + offset) + y))
            .opacity(opacity)
    };
    if pose.blur > 0. {
        return crate::animation::samples(pose, w / 1920.)
            .fold(plane(w, canvas), |plane, (x, y, alpha)| {
                plane.child(layer(x, y, alpha))
            });
    }
    layer(0., 0., pose.opacity)
}
fn plane(w: f32, canvas: OutputCanvas) -> Div {
    div()
        .absolute()
        .left_0()
        .top_0()
        .w(px(w))
        .h(px(canvas.height(w)))
        .overflow_hidden()
}
fn motion_background(frame: Arc<RenderImage>, canvas: OutputCanvas) -> impl IntoElement {
    img(frame)
        .absolute()
        .inset_0()
        .size_full()
        .object_fit(canvas.fit.mode())
}
fn background(c: &Cue, w: f32, canvas: OutputCanvas) -> Div {
    let mut view = plane(w, canvas).bg(rgb(crate::filters::solid(c)));
    let image = c
        .image
        .clone()
        .map(Resource::from)
        .or_else(|| (c.bg == "night").then(|| Resource::Embedded("night.jpg".into())))
        .map(|source| img(crate::filters::still(source, c.adjustment.as_ref())));
    if let Some(im) = image {
        view = view
            .child(
                im.absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(canvas.fit.mode()),
            )
            // Only the built-in demonstration artwork is intentionally shaded.
            // A file chosen by the operator must match the source RGB values.
            .when(c.image.is_none() && c.bg == "night", |d| {
                d.child(div().absolute().inset_0().bg(rgba(0x00000032)))
            });
    }
    view
}
pub(crate) fn items(
    c: &Cue,
    w: f32,
    canvas: OutputCanvas,
    hide_text: bool,
    hide_bg: bool,
    fonts: &WindowTextSystem,
    progress: Option<(Change, u32, bool)>,
    clock: Option<Instant>,
) -> Div {
    items_with_media(
        c,
        w,
        canvas,
        hide_text,
        hide_bg,
        fonts,
        progress,
        clock,
        None,
        Some(&Default::default()),
    )
}
fn items_with_media(
    c: &Cue,
    w: f32,
    canvas: OutputCanvas,
    hide_text: bool,
    hide_bg: bool,
    fonts: &WindowTextSystem,
    progress: Option<(Change, u32, bool)>,
    clock: Option<Instant>,
    camera: Option<&Arc<RenderImage>>,
    videos: Option<&crate::video_item::Frames>,
) -> Div {
    let mut view = plane(w, canvas);
    let global = progress.map_or(Some(Pose::REST), |(change, ms, enter)| {
        let (a, b) = change.text.poses(ms);
        if enter { b } else { a }
    });
    for layer in c.layers.iter() {
        let p = match (progress, &layer.timing) {
            (Some((change, ms, enter)), Some(timing)) => {
                if !enter && timing.delays[0] > change.prior_ms {
                    continue;
                }
                timing.pose(change.text, ms, enter, change.between)
            }
            _ => global,
        };
        let Some(pose) = p else {
            continue;
        };
        let cased = layer.display_case();
        let layer = cased.as_ref().unwrap_or(layer);
        let scale = w * pose.scale / 1920.;
        let [mut x, mut y, width, height] = layer.bounds.map(|v| v * scale);
        let center = (1. - pose.scale) * 0.5;
        x += w * (pose.left + center);
        y += canvas.height(w) * (pose.top + center);
        for (dx, dy, opacity) in crate::animation::samples(pose, w / 1920.) {
            let original = [x + dx, y + dy, width, height];
            let [x, y, width, height] = if let Some(crop) = layer.crop.as_deref() {
                let Some(visible) = crop.bounds(original) else {
                    continue;
                };
                visible
            } else {
                original
            };
            let hidden = if layer.image.is_some() || layer.camera.is_some() || layer.video.is_some()
            {
                hide_bg
            } else {
                hide_text
            };
            if !hidden && let Some((turn, extra)) = crate::animation::turn(layer, pose.rotation) {
                if let Some(turned) = turn.draw(layer, original, scale, opacity, extra, fonts) {
                    view = view.child(turned);
                    continue;
                }
                view = crate::rotation::retry(view);
            }
            if !hidden && let Some(panel) = &layer.panel {
                view = panel.behind(view, [x, y, width, height], scale, opacity);
            }
            let container = col()
                .opacity(opacity)
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .h(px(height))
                .overflow_hidden();
            let container = if let Some(panel) = &layer.panel {
                panel
                    .draw(container, scale)
                    .opacity(panel.opacity * opacity)
            } else {
                container
            };
            if let Some(plate) = &layer.camera {
                if !hide_bg {
                    view = view.child(plate.draw(container, layer.fit.mode(), camera));
                }
                continue;
            }
            if layer.video.is_some() {
                if !hide_bg {
                    view = view.child(crate::video_item::draw(container, layer, videos));
                }
                continue;
            }
            if let Some(path) = &layer.image {
                if !hide_bg {
                    view = view.child(crate::crop::draw(container, layer, path));
                }
                continue;
            }
            if hide_text {
                continue;
            }
            if let Some(item) = &layer.widget {
                view = view.child(item.render(layer, container, w));
                continue;
            }
            if layer.text.is_empty() {
                if layer.panel.is_some() {
                    view = view.child(container);
                }
                continue;
            }
            if let (Some(scroll), Some(start)) = (layer.scrolling, clock)
                && let Some(label) = scroll.render(layer, scale, fonts, start)
            {
                view = view.child(container.child(label));
                continue;
            }
            if let Some(label) = crate::animation::rotated(layer, scale, pose.rotation, fonts) {
                view = view.child(container.child(label));
                continue;
            }
            if let Some(label) = layer.rich.typeset(layer, fonts) {
                view = view.child(container.child(label));
                continue;
            }
            let (size, rich) = layer.rich.label(layer, fonts);
            let font = (size * scale).max(0.5);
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
                .child(rich);
            view = view.child(container.child(label));
        }
    }
    view
}
pub struct Output {
    pub(crate) desk: gpui::WeakEntity<Desk>,
    pub styles: crate::styles::Renderer,
    pub viewport: [f32; 2],
    pub snapshot: Option<crate::stage::Snapshot>,
    pub presented: video::Presented,
    pub(crate) item_frames: crate::video_item::Tracker,
    pub scene: Screen,
    pub stage: bool,
    pub focus: FocusHandle,
}
impl Render for Output {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::performance::frames::output(self.stage);
        self.item_frames.update(&self.scene, window);
        if !self.stage || self.snapshot.as_ref().is_some_and(|v| v.has_output()) {
            self.presented.update(self.scene.program_frame(), window);
            self.scene.animate(window);
        } else {
            self.presented.update(&None, window);
        }
        let view = window.viewport_size();
        self.viewport = [f32::from(view.width), f32::from(view.height)];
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
                if let Some(layout) = &self.snapshot {
                    layout.draw(&self.scene, w, window.text_system())
                } else {
                    self.scene.stage(w, window.text_system())
                }
            } else {
                self.styles.audience_view(
                    &self.scene,
                    self.viewport,
                    1.,
                    window.text_system(),
                    Some(&self.desk),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Screen, Show};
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
    fn stage_text_and_notes_are_recomputed_on_take() {
        let mut s = Show::new("Example", &[("A", "Intro"), ("B", "Next")]);
        s.data["slides"][&s.cues[0].id]["notes"] = json!("Note");
        s.compile().unwrap();
        let mut live = Screen::default();
        live.take(&s, 0);
        let held = live.clone();
        assert_eq!(held.labels()[1].text, "Note");
        assert_eq!(held.labels()[2].text, "B   Next");
        live.take(&s, 1);
        assert_eq!(live.labels()[0].text, "Next");
        assert_eq!(live.labels()[1].text, "");
        assert_eq!(live.labels()[2].text, "");
        assert_eq!(held.labels()[0].text, "Intro");
    }
}
