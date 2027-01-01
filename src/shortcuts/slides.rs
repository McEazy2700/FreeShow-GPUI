//! FreeShow layout-specific slide shortcuts. Only plain letters can target
//! cues. Imported documents never override operator bindings.
use super::*;
use std::{collections::BTreeMap, sync::Weak};

fn letter(key: &str) -> Option<char> {
    let mut chars = key.chars();
    let first = chars.next()?;
    if !first.is_alphabetic() || chars.next().is_some() {
        return None;
    }
    let mut lower = first.to_lowercase();
    let ch = lower.next()?;
    lower.next().is_none().then_some(ch)
}
pub(super) fn typed(k: &Keystroke) -> Option<char> {
    let m = k.modifiers;
    if m.control || m.alt || m.shift || m.platform || m.function {
        return None;
    }
    letter(&k.key)
}
fn assigned(show: &Show, c: &Cue) -> Option<char> {
    letter(string(&show.options(c)["actions"]["slide_shortcut"]["key"]))
}

#[derive(Default)]
pub(super) struct Index {
    source: Weak<Show>,
    slides: BTreeMap<char, usize>,
}
impl Index {
    pub(super) fn target(&mut self, show: &Arc<Show>, k: &Keystroke) -> Option<usize> {
        let letter = typed(k)?;
        if !self.source.ptr_eq(&Arc::downgrade(show)) {
            self.source = Arc::downgrade(show);
            self.slides.clear();
            for (i, c) in show.cues.iter().enumerate() {
                if !c.disabled
                    && let Some(key) = assigned(show, c)
                {
                    self.slides.entry(key).or_insert(i);
                }
            }
        }
        self.slides.get(&letter).copied()
    }
}

fn edited(show: &Show, idx: usize, key: Option<&Keystroke>, map: &Map) -> Result<Show> {
    let Some(c) = show.cues.get(idx) else {
        anyhow::bail!("Slide no longer exists")
    };
    let parent = string(&show.data["layouts"][show.layout()]["slides"][c.index]["id"]);
    ensure!(
        show.data["locked"] != true
            && show.data["slides"][parent]["locked"] != true
            && show.data["slides"][&c.id]["locked"] != true,
        "Show or slide is locked"
    );
    let letter = if let Some(key) = key {
        let Some(letter) = typed(key) else {
            anyhow::bail!("Use a single letter without modifiers")
        };
        if let Some(a) = map.lookup(key, true, false) {
            anyhow::bail!("Already assigned to {}", a.label())
        }
        if let Some((other, _)) = show
            .cues
            .iter()
            .enumerate()
            .find(|(i, c)| *i != idx && assigned(show, c) == Some(letter))
        {
            anyhow::bail!("Already assigned to slide {}", other + 1);
        }
        Some(letter)
    } else {
        None
    };

    let mut result = show.clone();
    let item = &mut result.order()[c.index];
    ensure!(item.is_object(), "Invalid layout entry");
    let options = if c.child {
        ensure!(
            item["children"].is_null() || item["children"].is_object(),
            "Invalid child list"
        );
        &mut item["children"][&c.id]
    } else {
        item
    };
    ensure!(
        options.is_null() || options.is_object(),
        "Invalid slide settings"
    );
    let actions = &mut options["actions"];
    ensure!(
        actions.is_null() || actions.is_object(),
        "Invalid slide actions"
    );
    if let Some(letter) = letter {
        actions["slide_shortcut"] = json!({"key":letter.to_string()});
    } else if let Some(obj) = actions.as_object_mut() {
        obj.remove("slide_shortcut");
    }
    ensure!(
        result.data["timestamps"].is_null() || result.data["timestamps"].is_object(),
        "Invalid show timestamps"
    );
    result.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
    result.compile()?;
    Ok(result)
}

impl Desk {
    fn assign_slide_key(
        &mut self,
        key: Option<&Keystroke>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let idx = self.selection.cue;
        let edited = edited(self.show(), idx, key, &self.shortcuts.map)?;
        self.checkpoint();
        self.selection.project.shows[self.selection.show] = Arc::new(edited);
        self.changed(w, cx);
        self.shortcuts.cancel();
        self.shortcuts.notice = format!("Updated slide {} in the current layout", idx + 1);
        self.sync(cx);
        Ok(())
    }
    pub(super) fn capture_shortcut(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let show = &self.selection.project.shows[self.selection.show];
        match &self.shortcuts.pending {
            Some(Pending::Slide(index, source)) => {
                if *index != self.selection.cue || !source.ptr_eq(&Arc::downgrade(show)) {
                    self.shortcuts.cancel();
                    self.shortcuts.notice =
                        "Selection changed. Select a slide and try again.".into();
                } else if let Err(e) = self.assign_slide_key(Some(k), w, cx) {
                    self.shortcuts.notice = e.to_string();
                }
            }
            Some(Pending::Listening(..)) => {
                if self.shortcuts.map.lookup(k, true, false).is_none()
                    && let Some(idx) = self.shortcuts.slides.target(show, k)
                {
                    self.shortcuts.notice =
                        format!("Already assigned to slide {} in this layout", idx + 1);
                    return;
                }
                self.shortcuts.capture(k);
            }
            _ => {}
        }
    }
    pub(super) fn slide_key_row(&self, cx: &Context<Self>) -> Div {
        let key = assigned(self.show(), self.cue());
        let mut line = row()
            .flex_wrap()
            .flex_none()
            .gap_2()
            .bg(crate::theme::chrome(0x242832))
            .p_2()
            .rounded_sm()
            .child(div().flex_1().min_w_0().truncate().child(format!(
                "Slide {} • {}",
                self.selection.cue + 1,
                self.show().name()
            )));
        if let Some(k) = key {
            let stroke = Keystroke {
                key: k.to_string(),
                modifiers: Default::default(),
                key_char: None,
            };
            let mut text = k.to_uppercase().to_string();
            if let Some(global) = self.shortcuts.map.lookup(&stroke, true, false) {
                text.push_str(&format!(" • In use by {}", global.label()));
            } else if self.cue().disabled {
                text.push_str(" • Disabled");
            }
            line = line.child(text);
        }
        if self.shortcuts.pending.is_none() {
            line = line.child(
                row()
                    .id("assign-slide-key")
                    .h(px(28.))
                    .px_2()
                    .rounded_sm()
                    .bg(crate::theme::chrome(0x434e68))
                    .cursor_pointer()
                    .hover(|d| d.bg(crate::theme::chrome(0x576279)))
                    .child("Assign letter")
                    .on_click(cx.listener(|d, _, w, cx| {
                        w.focus(&d.focus);
                        d.shortcuts.pending = Some(Pending::Slide(
                            d.selection.cue,
                            Arc::downgrade(&d.selection.project.shows[d.selection.show]),
                        ));
                        d.shortcuts.notice.clear();
                        cx.notify();
                    })),
            );
            if key.is_some() {
                line = line.child(
                    row()
                        .id("remove-slide-key")
                        .h(px(28.))
                        .px_2()
                        .rounded_sm()
                        .bg(crate::theme::chrome(0x303643))
                        .cursor_pointer()
                        .hover(|d| d.bg(crate::theme::chrome(0x576279)))
                        .child("Remove")
                        .on_click(cx.listener(|d, _, w, cx| {
                            w.focus(&d.focus);
                            if let Err(e) = d.assign_slide_key(None, w, cx) {
                                d.shortcuts.notice = e.to_string();
                            }
                            cx.notify();
                        })),
                );
            }
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::{Index, Map, Preset, assigned, edited};
    use crate::{Show, json};
    use gpui::Keystroke;
    use std::sync::Arc;
    fn key(k: &str) -> Keystroke {
        Keystroke::parse(k).unwrap()
    }

    #[test]
    fn slide_keys_round_trip_in_parent_and_child_layout_actions() {
        let raw = json!(["show",{"name":"Example","settings":{"activeLayout":"main"},
        "layouts":{"main":{"slides":[{"id":"p","actions":{"clearAudio":true},"children":{"c":{"nextTimer":4}}}]}},
        "slides":{"p":{"group":"Verse","children":["c"],"items":[]},"c":{"items":[]}}}]);
        let show = Show::parse(&raw.to_string()).unwrap();
        let map = Map::defaults(Preset::FreeShow);
        let parent = edited(&show, 0, Some(&key("j")), &map).unwrap();
        let child = edited(&parent, 1, Some(&key("k")), &map).unwrap();
        let parsed = Show::parse(std::str::from_utf8(&child.export().unwrap()).unwrap()).unwrap();
        assert_eq!(assigned(&parsed, &parsed.cues[1]), Some('k'));
        assert_eq!(assigned(&parsed, &parsed.cues[0]), Some('j'));
        let removed = edited(&parsed, 0, None, &map).unwrap();
        assert_eq!(assigned(&removed, &removed.cues[0]), None);
        assert_eq!(
            removed.options(&removed.cues[0])["actions"]["clearAudio"],
            true
        );
        assert_eq!(removed.options(&removed.cues[1])["nextTimer"], 4);
    }
    #[test]
    fn duplicate_reserved_and_modified_keys_do_not_override_a_cue() {
        let map = Map::defaults(Preset::FreeShow);
        let show = Show::new("Rehearsal", &[("Intro", "One"), ("Verse", "Two")]);
        let first = Arc::new(edited(&show, 0, Some(&key("j")), &map).unwrap());
        for k in ["j", "b", "l", "ctrl-k", "shift-k", "1", "."] {
            assert!(edited(&first, 1, Some(&key(k)), &map).is_err(), "{k}");
        }
        let mut index = Index::default();
        assert_eq!(index.target(&first, &key("j")), Some(0));
        assert_eq!(index.target(&first, &key("ctrl-j")), None);
        let second = Arc::new(edited(&first, 0, Some(&key("k")), &map).unwrap());
        assert_eq!(index.target(&second, &key("j")), None);
        assert_eq!(index.target(&second, &key("k")), Some(0));
        let mut locked = show.clone();
        locked.data["locked"] = json!(true);
        assert!(edited(&locked, 0, Some(&key("k")), &map).is_err());
    }
}
