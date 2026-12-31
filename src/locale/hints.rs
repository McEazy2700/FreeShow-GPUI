//! A language change updates hint text in existing native inputs, preserving
//! selections, IME state, undo history and every byte of the field value.
use super::tr;
use gpui::{App, WeakEntity, Window};
use gpui_component::input::InputState;
use std::cell::RefCell;

type Entry = (WeakEntity<InputState>, &'static str);
thread_local! {
    static HINTS:RefCell<Vec<Entry>>=const{RefCell::new(Vec::new())};
}

pub(crate) fn watch(field: &crate::Field, hint: &'static str) {
    if hint.is_empty() || !hint.starts_with(|c: char| c.is_ascii_uppercase()) {
        return;
    }
    HINTS.with_borrow_mut(|hints| {
        // Editors are frequently replaced while presenting. Compact dead
        // handles before growing instead of retaining one observer per edit.
        if hints.len() == hints.capacity() {
            hints.retain(|(field, _)| field.upgrade().is_some());
            hints.reserve(32);
        }
        hints.push((field.downgrade(), hint));
    });
}
pub(super) fn refresh(w: &mut Window, cx: &mut App) {
    HINTS.with_borrow_mut(|hints| {
        hints.retain(|(field, hint)| {
            let Some(field) = field.upgrade() else {
                return false;
            };
            field.update(cx, |state, cx| state.set_placeholder(tr(hint), w, cx));
            true
        });
    });
}
