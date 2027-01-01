//! Monitor assignments and native GPUI output windows. The operator preview
//! and remote clients always see the unfiltered master scene.
mod api;
mod model;
mod panel;
#[path = "../scenes/displays.rs"]
mod scene_bindings;
#[cfg(test)]
mod tests;
use crate::stage::{Cache, Target};
use crate::{Desk, Field, Output, Screen, field, home, value};
use anyhow::{Context as _, Result, ensure};
use gpui::{
    App, AppContext, Bounds, Context, PlatformDisplay, Window, WindowBounds, WindowHandle,
    WindowOptions, point, px, size,
};
use model::*;

#[derive(Clone, Debug)]
pub enum Action {
    Toggle(usize),
    Add,
    AddStage,
    SetStage(usize, Target),
    Stages(bool),
    Remove(usize),
    Confirm(usize),
    Cancel,
    Choose(usize, Option<String>),
    SetMode(usize, Mode),
    Preset(usize, [u16; 2]),
    Custom(usize),
    Layer(usize, Layer),
    ResetLayers(usize),
    Apply(usize),
    All(bool),
}
pub struct Manager {
    config: Config,
    states: Vec<State>,
    stage_cache: Vec<Cache>,
    inputs: Vec<[Field; 2]>,
    monitors: Vec<Device>,
    operator: Option<String>,
    confirm: Option<usize>,
    error: Option<String>,
}
fn key(d: &dyn PlatformDisplay) -> String {
    d.uuid()
        .ok()
        .filter(|u| !u.is_nil())
        .map(|u| u.to_string())
        .unwrap_or_else(|| format!("platform-{}", u32::from(d.id())))
}
fn monitors(cx: &App) -> Vec<Device> {
    cx.displays()
        .into_iter()
        .map(|d| {
            let b = d.bounds();
            Device {
                key: key(d.as_ref()),
                bounds: [b.origin.x, b.origin.y, b.size.width, b.size.height]
                    .map(|v| f32::from(v).round() as i32),
            }
        })
        .collect()
}
fn operator(w: &Window, cx: &App) -> Option<String> {
    w.display(cx).map(|d| key(d.as_ref()))
}
fn inputs(p: &Profile, w: &mut Window, cx: &mut Context<Desk>) -> [Field; 2] {
    p.placement
        .size
        .map(|n| field(&n.to_string(), "px", 1, w, cx))
}
fn path() -> std::path::PathBuf {
    home().join("displays.json")
}
impl Manager {
    pub fn new(legacy: Option<usize>, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let monitors = monitors(cx);
        let (config, error) = match Config::load(&path(), legacy, &monitors) {
            Ok(mut c) => {
                let mut changed = false;
                for profile in c.0.iter_mut().skip(STAGE + 1) {
                    if profile.routing_id.is_none() {
                        profile.routing_id = Some(crate::show::id());
                        changed = true;
                    }
                }
                let error = if changed {
                    c.save(&path())
                        .err()
                        .map(|e| format!("Cannot assign output IDs • {e}"))
                } else {
                    None
                };
                (c, error)
            }
            Err(e) => (
                Config::default(),
                Some(format!("Cannot read displays.json • {e}")),
            ),
        };
        cx.observe_window_bounds(w, |d, w, cx| {
            let current = operator(w, cx);
            if current != d.displays.operator {
                d.displays.operator = current;
                cx.notify();
            }
        })
        .detach();
        Self {
            inputs: config.0.iter().map(|p| inputs(p, w, cx)).collect(),
            states: vec![State::Closed; config.0.len()],
            stage_cache: (0..config.0.len()).map(|_| Cache::default()).collect(),
            config,
            error,
            monitors,
            operator: operator(w, cx),
            confirm: None,
        }
    }
    pub(crate) fn is_stage(&self, i: usize) -> bool {
        self.config.target(i).is_some()
    }
    pub(crate) fn title(&self, i: usize) -> String {
        self.config.title(i)
    }
    pub(crate) fn assigned_stage(&self, key: &str) -> Option<String> {
        self.config
            .0
            .iter()
            .enumerate()
            .find(|(_, p)| matches!(&p.stage,Some(Target::Saved(k)) if k==key))
            .map(|(n, _)| self.title(n))
    }
    pub(crate) fn uses_timer(&self, designer: &crate::stage::Designer, id: Option<&str>) -> bool {
        designer.uses_timer(id)
            || self
                .config
                .0
                .iter()
                .filter_map(|p| p.stage.as_ref())
                .any(|t| designer.pinned_timer(t, id))
    }
    pub fn count(&self) -> usize {
        self.config.0.len()
    }
    pub(crate) fn style(&self, i: usize) -> Result<crate::styles::Style> {
        ensure!(
            i < self.count() && !self.is_stage(i),
            "Choose an audience display"
        );
        Ok(self.config.0[i].style.clone())
    }
    pub(crate) fn save_style(&mut self, i: usize, style: crate::styles::Style) -> Result<()> {
        ensure!(
            i < self.count() && !self.is_stage(i),
            "Choose an audience display"
        );
        let mut next = self.config.clone();
        next.0[i].style = style;
        self.commit(next)
    }
    pub(crate) fn window_size(&self, i: usize) -> [f32; 2] {
        self.config.0[i].placement.size.map(f32::from)
    }
    fn commit(&mut self, config: Config) -> Result<()> {
        if let Some(e) = &self.error {
            anyhow::bail!(e.clone());
        }
        config.save(&path())?;
        self.config = config;
        Ok(())
    }
}
impl Hidden {
    fn apply(&self, screen: &Screen) -> Screen {
        let mut copy = screen.clone();
        copy.hide_text |= self.text;
        if self.text {
            copy.item_visibility = None;
        }
        copy.hide_bg |= self.media;
        if copy.hide_bg {
            copy.motion = None;
            copy.camera_item = None;
            copy.video_items = Default::default();
            copy.old_video_items = Default::default();
        }
        if self.message {
            copy.effect = None;
            copy.clear_overlays(true);
        }
        if self.timer {
            copy.timer = None;
            copy.named_timer = None;
        }
        if self.drawing {
            copy.strokes = Default::default();
            copy.spot = None;
        }
        copy
    }
}
type Handle = WindowHandle<Output>;
fn close(handle: Option<Handle>, cx: &mut Context<Desk>) {
    if let Some(handle) = handle {
        let _ = handle.update(cx, |_, win, _| win.remove_window());
    }
}
impl Desk {
    pub(crate) fn any_stage_open(&self) -> bool {
        self.outputs
            .iter()
            .enumerate()
            .any(|(i, out)| out.is_some() && self.displays.is_stage(i))
    }
    fn snapshot_for(&self, i: usize) -> Option<crate::stage::Snapshot> {
        let target = self.displays.config.target(i)?;
        if i == STAGE && (target == &Target::Follow || self.designer.follows_peer()) {
            return self.stage_snapshot();
        }
        self.stage_assignment(target, self.displays.stage_cache[i].clone())
    }
    pub(crate) fn scene_for(&self, i: usize) -> Screen {
        if let Some(target) = self.displays.config.target(i) {
            let mut stage = self.screen.clone();
            stage.camera_item = None;
            if stage.hide_bg || !self.designer.uses_motion(target) {
                stage.motion = None;
                stage.video_items = Default::default();
                stage.old_video_items = Default::default();
            }
            stage
        } else {
            let mut scene = if self.screen.scenes.active() {
                self.displays.scene_mask(i, &self.scene_program(i))
            } else {
                self.displays.scene_mask(i, &self.screen)
            };
            if !scene.hide_bg
                && let Some(frame) = self.live.source_frame(i, self.outputs[i])
            {
                scene.motion = Some(frame);
            }
            scene
        }
    }
    // Update only the shared image pointer for video/camera frames. The rest
    // of the scene and stage layout are updated on operator changes and ticks.
    pub fn display_video(&mut self, cx: &mut Context<Self>) {
        for (i, output) in self.outputs.iter_mut().enumerate() {
            let Some(handle) = output else {
                continue;
            };
            let receives_video = if let Some(target) = self.displays.config.target(i) {
                self.designer.uses_motion(target)
            } else {
                !self.displays.config.0[i].hidden.media
                    && self.screen.scenes.motion(i, self.live.on_air())
            };
            if self.screen.hide_bg || !receives_video {
                continue;
            }
            let source = self.live.source_frame(i, Some(*handle));
            if handle
                .update(cx, |o, _, cx| {
                    // Taking a camera live can clear a previously hidden background
                    // on a frame tick, without a separate operator command.
                    o.scene.hide_bg = false;
                    o.scene.motion = if o.stage {
                        self.screen.motion.clone()
                    } else {
                        source.or_else(|| self.screen.motion.clone())
                    };
                    if o.stage || self.screen.scenes.slide_media(i) {
                        o.scene.video_items = self.screen.video_items.clone();
                    }
                    if !o.stage {
                        o.scene.camera_item = self.screen.camera_item.clone();
                    }
                    cx.notify();
                })
                .is_err()
            {
                *output = None;
            }
        }
    }
    pub fn sync_displays(&mut self, cx: &mut Context<Self>) {
        for i in 0..self.outputs.len() {
            let Some(handle) = self.outputs[i] else {
                continue;
            };
            let scene = self.scene_for(i);
            let style = self
                .screen
                .scenes
                .style(i, &self.displays.config.0[i].style);
            let snapshot = self.snapshot_for(i);
            if self
                .displays
                .config
                .target(i)
                .is_some_and(|t| !self.designer.available(t))
            {
                self.stop_display(i, cx);
                self.status = format!(
                    "{} closed • Assigned stage layout unavailable",
                    self.displays.title(i)
                );
                continue;
            }
            if handle
                .update(cx, move |o, _, cx| {
                    o.styles.set_style(style);
                    o.scene = scene;
                    o.snapshot = snapshot;
                    cx.notify();
                })
                .is_err()
            {
                self.outputs[i] = None;
            }
        }
    }
    fn open_display(&mut self, i: usize, target: Binding, cx: &mut Context<Self>) -> Result<()> {
        self.displays
            .config
            .check_conflicts(i, &target, &self.displays.states)?;
        if let Some(t) = self.displays.config.target(i) {
            ensure!(
                self.designer.available(t),
                "{} layout unavailable. Choose a saved layout in Settings.",
                self.displays.title(i)
            );
        }
        // Re-resolve the persisted UUID at creation time. GPUI's numeric
        // DisplayId on Windows is an enumeration index that can be reassigned.
        let device = cx
            .displays()
            .into_iter()
            .find(|d| key(d.as_ref()) == target.key)
            .context("Display disconnected")?;
        let bounds = if target.fullscreen {
            WindowBounds::Fullscreen(device.bounds())
        } else {
            let b = device.bounds();
            let [x, y, w, h] = window_rect(
                [b.origin.x, b.origin.y, b.size.width, b.size.height]
                    .map(|v| f32::from(v).round() as i32),
                target.requested.size,
                i,
            );
            WindowBounds::Windowed(Bounds::new(
                point(px(x as f32), px(y as f32)),
                size(px(w as f32), px(h as f32)),
            ))
        };
        let stage = self.displays.is_stage(i);
        let snapshot = self.snapshot_for(i);
        let scene = self.scene_for(i);
        let styles = crate::styles::Renderer::new(
            self.screen
                .scenes
                .style(i, &self.displays.config.0[i].style),
        );
        let label = if i == 0 {
            "FreeShow • Output".to_owned()
        } else {
            format!("FreeShow • {}", self.displays.title(i))
        };
        let desk = cx.entity().downgrade();
        let handle = cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                display_id: Some(device.id()),
                focus: false,
                ..Default::default()
            },
            move |win, cx| {
                win.set_window_title(&label);
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    win.focus(&focus);
                    Output {
                        desk,
                        styles,
                        viewport: [0.; 2],
                        snapshot,
                        presented: Default::default(),
                        item_frames: Default::default(),
                        scene,
                        stage,
                        focus,
                    }
                })
            },
        )?;
        // A failed replacement must leave the live output untouched.
        close(self.outputs[i].replace(handle), cx);
        self.displays.states[i] = State::Open(target);
        Ok(())
    }
    fn stop_display(&mut self, i: usize, cx: &mut Context<Self>) {
        self.displays.states[i] = State::Closed;
        close(self.outputs[i].take(), cx);
    }
    fn start_display(&mut self, i: usize, cx: &mut Context<Self>) -> Result<()> {
        let manager = &self.displays;
        let target = manager.config.resolve(
            i,
            &manager.monitors,
            manager.operator.as_deref(),
            &manager.states,
        )?;
        self.open_display(i, target, cx)
    }
    pub fn poll_displays(&mut self, cx: &mut Context<Self>) -> bool {
        let list = monitors(cx);
        let changed = list != self.displays.monitors;
        let mut redraw = changed;
        if changed {
            self.displays.monitors = list;
        }
        for i in 0..self.outputs.len() {
            let old = &self.displays.states[i];
            if matches!(old, State::Closed) {
                continue;
            }
            let live = self.outputs[i].is_some_and(|h| h.read(cx).is_ok());
            let next = old.reconcile(&self.displays.monitors, live);
            if *old == next {
                continue;
            }
            redraw = true;
            match next {
                State::Suspended(b) => {
                    close(self.outputs[i].take(), cx);
                    self.displays.states[i] = State::Suspended(b);
                    self.status = format!(
                        "{} display disconnected • Waiting for reconnection",
                        self.displays.title(i)
                    );
                }
                State::Closed => self.stop_display(i, cx),
                State::Open(target) => match self.open_display(i, target, cx) {
                    Ok(()) => {
                        self.status = format!("{} display reconnected", self.displays.title(i))
                    }
                    Err(e) => {
                        self.displays.states[i] = State::Closed;
                        self.status = format!("Cannot restore {} • {e}", self.displays.title(i));
                    }
                },
            }
        }
        redraw
    }
    pub fn display_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        let confirmed = self.displays.confirm.take();
        self.displays.operator = operator(w, cx);
        self.poll_displays(cx);
        let count = self.displays.count();
        match &a {
            Add | AddStage | All(_) | Stages(_) | Cancel => {}
            SetStage(i, _) => ensure!(
                *i >= STAGE && *i < count && self.displays.is_stage(*i),
                "Choose a stage output"
            ),
            Toggle(i)
            | Remove(i)
            | Confirm(i)
            | Choose(i, _)
            | SetMode(i, _)
            | Preset(i, _)
            | Custom(i)
            | Layer(i, _)
            | ResetLayers(i)
            | Apply(i) => ensure!(*i < count, "Select an output"),
        }
        ensure!(
            !self.locked
                || !matches!(
                    a,
                    Layer(..) | ResetLayers(_) | Apply(_) | Confirm(_) | SetStage(..)
                ),
            "Unlock output first"
        );
        match a {
            Toggle(i) => {
                if self.displays.states[i].binding().is_some() {
                    self.stop_display(i, cx);
                } else {
                    self.start_display(i, cx)?;
                }
                w.activate_window();
            }
            Apply(i) => {
                self.start_display(i, cx)?;
                w.activate_window();
            }
            All(open) | Stages(open) => {
                let stages = matches!(a, Stages(_));
                let mut errors = vec![];
                for i in 0..count {
                    if self.displays.is_stage(i) != stages {
                        continue;
                    }
                    if !open {
                        self.stop_display(i, cx);
                    } else if matches!(self.displays.states[i], State::Closed)
                        && let Err(e) = self.start_display(i, cx)
                    {
                        errors.push(e.to_string());
                    }
                }
                w.activate_window();
                ensure!(errors.is_empty(), "{}", errors.join(" • "));
            }
            SetStage(i, target) => {
                self.assign_stage_outputs(&[i], target)?;
            }
            Add | AddStage => {
                let mut next = self.displays.config.clone();
                next.0.push(Profile {
                    routing_id: Some(crate::show::id()),
                    stage: matches!(a, AddStage).then_some(Target::Follow),
                    ..Default::default()
                });
                self.displays.commit(next)?;
                self.displays.states.push(State::Closed);
                self.displays.stage_cache.push(Cache::default());
                self.displays
                    .inputs
                    .push(inputs(&Profile::default(), w, cx));
                self.outputs.push(None);
            }
            Remove(i) => {
                ensure!(i > STAGE, "Cannot remove primary outputs");
                self.displays.confirm = Some(i);
            }
            Confirm(i) => {
                ensure!(
                    i > STAGE && confirmed == Some(i),
                    "Confirm output removal first"
                );
                let mut next = self.displays.config.clone();
                next.0.remove(i);
                self.displays.commit(next)?;
                self.stop_display(i, cx);
                self.screen.scenes.remove_display(i);
                self.outputs.remove(i);
                self.displays.inputs.remove(i);
                self.displays.states.remove(i);
                self.displays.stage_cache.remove(i);
                self.style_editor = None;
                for n in i..self.outputs.len() {
                    if let Some(h) = self.outputs[n] {
                        let _ = h.update(cx, |_, win, _| {
                            win.set_window_title(&format!("FreeShow • {}", self.displays.title(n)))
                        });
                    }
                }
            }
            Cancel => {}
            _ => {
                let mut next = self.displays.config.clone();
                if let Layer(i, _) | ResetLayers(i) = &a {
                    ensure!(!self.displays.is_stage(*i), "Choose an audience output");
                }
                let mut resized = None;
                match a {
                    Choose(i, key) => next.0[i].placement.monitor = key,
                    SetMode(i, mode) => next.0[i].placement.mode = mode,
                    Preset(i, size) => {
                        next.0[i].placement.size = size;
                        next.0[i].placement.mode = Mode::Windowed;
                        resized = Some(i);
                    }
                    Custom(i) => {
                        let [width, height] = &self.displays.inputs[i];
                        let parse = |v: &Field| {
                            value(v, cx)
                                .trim()
                                .parse::<u16>()
                                .context("Enter whole pixel dimensions")
                        };
                        next.0[i].placement.size = [parse(width)?, parse(height)?];
                        next.0[i].placement.mode = Mode::Windowed;
                    }
                    Layer(i, layer) => next.0[i].hidden.toggle(layer),
                    ResetLayers(i) => next.0[i].hidden = Default::default(),
                    _ => unreachable!(),
                }
                self.displays.commit(next)?;
                if let Some(i) = resized {
                    self.displays.inputs[i] = inputs(&self.displays.config.0[i], w, cx);
                }
            }
        }
        Ok(())
    }
}
