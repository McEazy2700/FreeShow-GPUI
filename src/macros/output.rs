//! Pointer actions belong to the real audience window only. A project cannot
//! enable the handler by declaring an action or assigning one to an item.
use super::*;
use gpui::WeakEntity;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    press: Option<String>,
    release: Option<String>,
}

impl Binding {
    pub(crate) fn read(v: &V) -> Option<Arc<Self>> {
        let key = |field: &str| {
            let s = v.get(field)?.as_str()?;
            (model::checked(s).ok()? == s).then(|| s.to_owned())
        };
        let b = Self {
            press: key("press"),
            release: key("release"),
        };
        (b.press.is_some() || b.release.is_some()).then(|| Arc::new(b))
    }
}

fn eligible(s: &Screen) -> bool {
    !s.hide_text
        && s.spot.is_none()
        && !s.visibility_changing()
        && !s.change.is_some_and(|c| c.active())
        && s.overlay_layers.empty()
        && s.overlay.is_empty()
        && s.current.as_ref().is_some_and(|c| !c.disabled)
}

impl Desk {
    pub(super) fn trigger_item(
        &mut self,
        binding: &Arc<Binding>,
        key: &str,
        cx: &mut Context<Self>,
    ) {
        self.macro_guard();
        if !self.macros.output_buttons.contains(key) || !eligible(&self.screen) {
            return;
        }
        let Some((show, n)) = self.screen.position.as_ref() else {
            return;
        };
        let matches = |cue: &Cue| {
            cue.layers
                .iter()
                .any(|l| l.button.as_ref().is_some_and(|b| Arc::ptr_eq(binding, b)))
        };
        // Re-check the held frame and the source document. After a project
        // edit, stale items must never trigger newly reviewed actions by ID.
        if !self.screen.current.as_deref().is_some_and(matches)
            || !self
                .project()
                .shows
                .iter()
                .find(|s| &s.key == show)
                .and_then(|s| s.cues.get(*n))
                .is_some_and(|c| !c.disabled && matches(c))
        {
            return;
        }
        let Some(plan) = self
            .macros
            .armed
            .get(&Target::Button(key.to_owned()))
            .cloned()
        else {
            return;
        };
        if let Err(e) = self.begin_macro(plan, Source::Output, cx) {
            self.status = e.to_string();
        }
        cx.notify();
    }
}

pub(crate) fn hit_regions(mut frame: Div, scene: &Screen, w: f32, desk: &WeakEntity<Desk>) -> Div {
    if !eligible(scene) {
        return frame;
    }
    let Some(cue) = &scene.current else {
        return frame;
    };
    let scale = w / 1920.;
    for l in cue.layers.iter() {
        let Some(b) = &l.button else { continue };
        if l.image.is_some() && scene.hide_bg
            || l.text.is_empty() && l.image.is_none() && l.panel.is_none() && l.widget.is_none()
        {
            continue;
        }
        let [x, y, width, height] = l.bounds.map(|v| v * scale);
        let [press, release] = [false, true].map(|up| {
            let target = desk.clone();
            let b = b.clone();
            move |cx: &mut App| {
                let key = if up { &b.release } else { &b.press };
                if let Some(key) = key {
                    let _ = target.update(cx, |desk, cx| desk.trigger_item(&b, key, cx));
                }
            }
        });
        let id = SharedString::from(format!("output-item-{}-{:p}", l.item, Arc::as_ptr(b)));
        frame = frame.child(
            div()
                .id(id)
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .h(px(height))
                .occlude()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                    // GPUI records the press during bubbling for on_click.
                    // Stop only a double-click to prevent fullscreen changes.
                    if event.click_count > 1 {
                        cx.stop_propagation();
                        return;
                    }
                    press(cx);
                })
                .on_click(move |event, _, cx| {
                    cx.stop_propagation();
                    if let ClickEvent::Mouse(e) = event
                        && e.up.button == MouseButton::Left
                        && e.down.click_count == 1
                    {
                        release(cx);
                    }
                }),
        );
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::{Binding, json};
    #[test]
    fn button_ids_are_bounded_and_independent() {
        assert!(Binding::read(&json!({"press":false,"release":" "})).is_none());
        assert!(Binding::read(&json!({"press":"k".repeat(161),"release":" k"})).is_none());
        let b = Binding::read(&json!({"press":"A","release":"B"})).unwrap();
        assert_eq!(b.press.as_deref(), Some("A"));
        assert_eq!(b.release.as_deref(), Some("B"));
    }
}
