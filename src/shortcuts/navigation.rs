//! Optional presenter keys are scoped to Show mode. Delayed number input
//! belongs to one layout and cannot outlive another operator command.
use super::*;
use icu_normalizer::DecomposingNormalizer;
use icu_properties::{CodePointSetData, props::Diacritic};
use std::{collections::BTreeMap, sync::Weak, time::Instant};

const PAUSE: Duration = Duration::from_millis(300);

fn initial(text: &str) -> Option<char> {
    let marks = CodePointSetData::new::<Diacritic>();
    let ch = text
        .chars()
        .find(|c| c.is_alphabetic() && !marks.contains(*c))?;
    DecomposingNormalizer::new_nfd()
        .normalize_iter(ch.to_lowercase())
        .find(|&c| !marks.contains(c))
}
#[derive(Default)]
struct Letters {
    owner: Weak<Show>,
    cues: BTreeMap<char, usize>,
}
impl Letters {
    fn find(&mut self, show: &Arc<Show>, key: &Keystroke) -> Option<usize> {
        let ch = slides::typed(key)?;
        let letter = initial(ch.encode_utf8(&mut [0; 4]))?;
        if !self.owner.ptr_eq(&Arc::downgrade(show)) {
            self.owner = Arc::downgrade(show);
            self.cues.clear();
            for (index, cue) in show.cues.iter().enumerate() {
                if !cue.disabled
                    && let Some(c) = initial(&cue.text)
                {
                    self.cues.entry(c).or_insert(index);
                }
            }
        }
        self.cues.get(&letter).copied()
    }
}
#[derive(Default)]
pub(crate) struct Navigation {
    letters: Letters,
    // None means overflow. Keep rejecting digits until the pause.
    number: Option<usize>,
    last: Option<Instant>,
    task: Option<Task<()>>,
}
impl Navigation {
    fn append(&mut self, digit: usize, now: Instant) {
        let value = if self.last.is_some_and(|t| now.duration_since(t) < PAUSE) {
            self.number
        } else {
            Some(0)
        };
        self.number = value
            .and_then(|v| v.checked_mul(10))
            .and_then(|v| v.checked_add(digit));
        self.last = Some(now);
    }
    fn finish(&mut self) -> Option<usize> {
        self.last = None;
        self.number.take()?.checked_sub(1)
    }
    pub(crate) fn cancel(&mut self) {
        self.task = None;
        self.finish();
    }
}
fn digit(key: &Keystroke) -> Option<usize> {
    if key.modifiers != Modifiers::default() {
        return None;
    }
    match key.key.as_bytes() {
        [n @ b'0'..=b'9'] => Some((n - b'0') as usize),
        _ => None,
    }
}

impl Desk {
    fn accepts_navigation(&self, w: &Window) -> bool {
        self.page == "Show"
            && self.focus.is_focused(w)
            && self.menu.is_empty()
            && self.popup.is_none()
            && !self.marks.active()
            && !self.project_home_visible()
            && !self.welcome.active()
            && !self.locked
            && self.selection.show < self.project().shows.len()
    }
    pub(super) fn navigation_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.prefs.number_keys
            && self.page == "Show"
            && self.focus.is_focused(w)
            && let Some(n) = digit(&e.keystroke)
        {
            if !self.accepts_navigation(w) {
                self.shortcuts.nav.cancel();
                return true;
            }
            if e.is_held {
                return true;
            }
            let owner = Arc::downgrade(&self.selection.project.shows[self.selection.show]);
            let nav = &mut self.shortcuts.nav;
            nav.append(n, Instant::now());
            nav.task = Some(cx.spawn_in(w, async move |this, cx| {
                Timer::after(PAUSE).await;
                let _ = this.update_in(cx, |d, w, cx| {
                    let Some(index) = d.shortcuts.nav.finish() else {
                        return;
                    };
                    if d.prefs.number_keys
                        && w.is_window_active()
                        && d.accepts_navigation(w)
                        && owner.ptr_eq(&Arc::downgrade(
                            &d.selection.project.shows[d.selection.show],
                        ))
                        && d.show().cues.get(index).is_some_and(|c| !c.disabled)
                    {
                        d.handle(Take(index), w, cx);
                    }
                });
            }));
            return true;
        }
        self.shortcuts.nav.cancel();
        false
    }
    pub(crate) fn operator_uses_letter(&self, ch: char) -> bool {
        Keystroke::parse(&ch.to_string())
            .is_ok_and(|k| self.shortcuts.map.lookup(&k, true, false).is_some())
    }
    pub(super) fn group_letter(&self, k: &Keystroke, w: &Window) -> Option<usize> {
        if !self.accepts_navigation(w) {
            return None;
        }
        let mut plain = k.clone();
        plain.modifiers.shift = false;
        self.group_target(slides::typed(&plain)?, k.modifiers.shift)
    }
    pub(super) fn auto_letter(&mut self, k: &Keystroke, w: &Window) -> Option<usize> {
        if !self.prefs.auto_letter_shortcut || !self.accepts_navigation(w) {
            return None;
        }
        self.shortcuts
            .nav
            .letters
            .find(&self.selection.project.shows[self.selection.show], k)
    }
}

#[cfg(test)]
mod tests {
    use super::{Letters, Navigation, PAUSE, digit, initial};
    use crate::Show;
    use gpui::Keystroke;
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    #[test]
    fn first_enabled_initial_is_reindexed_when_show_changes() {
        let mut show = Show::new(
            "Initials",
            &[("Intro", "Earth"), ("Verse", "1. Élan"), ("Outro", "East")],
        );
        Arc::make_mut(&mut show.cues[0]).disabled = true;
        let mut index = Letters::default();
        let key = Keystroke::parse("e").unwrap();
        let show = Arc::new(show);
        assert_eq!(index.find(&show, &key), Some(1));
        assert_eq!(
            index.find(&show, &Keystroke::parse("shift-e").unwrap()),
            None
        );
        assert_eq!(Arc::strong_count(&show), 1);
        let next = Arc::new(Show::new("Second", &[("Intro", "No match")]));
        assert_eq!(index.find(&next, &key), None);
    }

    #[test]
    fn accents_numbers_articles_and_punctuation() {
        for (text, want) in [
            ("1. Éclair", 'e'),
            (" 25 ‘Αθήνα’", 'α'),
            ("… мир", 'м'),
            ("12: 行", '行'),
            ("0 - E\u{301}clair", 'e'),
        ] {
            assert_eq!(initial(text), Some(want));
        }
        assert_eq!(initial(" 1. …"), None);
        assert_eq!(digit(&Keystroke::parse("ctrl-1").unwrap()), None);
        assert_eq!(digit(&Keystroke::parse("4").unwrap()), Some(4));
    }
    #[test]
    fn multi_digit_timeout_cancellation_zero_and_overflow() {
        let mut n = Navigation::default();
        let t = Instant::now();
        n.append(1, t);
        n.append(2, t + Duration::from_millis(299));
        assert_eq!(n.finish(), Some(11));
        n.append(1, t);
        n.append(2, t + PAUSE);
        assert_eq!(n.finish(), Some(1));
        n.append(0, t);
        assert_eq!(n.finish(), None);
        for _ in 0..100 {
            n.append(9, t);
        }
        n.append(1, t);
        assert_eq!(n.finish(), None);
        n.append(3, t);
        n.cancel();
        assert_eq!(n.finish(), None);
    }
}

#[derive(Clone, Copy)]
enum OptionKey {
    Numbers,
    Initials,
    Next,
}
impl Desk {
    pub(crate) fn navigation_switches(&self, cx: &Context<Self>) -> Div {
        row().gap_2().flex_wrap().flex_none().children([
            (OptionKey::Numbers, "Slide numbers", self.prefs.number_keys),
            (OptionKey::Initials, "First letter", self.prefs.auto_letter_shortcut),
            (OptionKey::Next,"Next project item",self.prefs.next_item),
        ].into_iter().map(|(setting,name,checked)| {
            row().id(name).px_2().h(px(28.)).rounded_sm().cursor_pointer().flex_none()
                .bg(crate::theme::chrome(if checked {0x922561} else {0x303643}))
                .hover(|d|d.bg(crate::theme::chrome(0x576279)))
                .child(format!("{}  {}", if checked {"✓"} else {"○"}, crate::locale::tr(name)))
                .on_click(cx.listener(move |d,_,w,cx| {
                    let mut prefs=d.prefs.clone();
                    match setting {
                        OptionKey::Numbers=>prefs.number_keys=!prefs.number_keys,
                        OptionKey::Initials=>prefs.auto_letter_shortcut=!prefs.auto_letter_shortcut,
                        OptionKey::Next=>prefs.next_item=!prefs.next_item,
                    }
                    match prefs.save() {
                        Ok(())=> {
                            d.prefs=prefs;
                            d.shortcuts.notice=match setting {
                                OptionKey::Numbers if d.prefs.number_keys => "Type the slide number in Show mode. Wait 300 ms to present it.",
                                OptionKey::Initials if d.prefs.auto_letter_shortcut => "Unused letters present the first matching slide in Show mode.",
                                OptionKey::Next if d.prefs.next_item => "Moving past a show continues to the adjacent show.",
                                _ => "Preference saved",
                            }.into()
                        }
                        Err(err)=> d.shortcuts.notice=err.to_string(),
                    }
                    w.focus(&d.focus);
                    cx.notify();
                }))
        }))
    }
    pub(crate) fn adjacent_show(&self, forward: bool) -> Option<(usize, usize)> {
        let shows = &self.selection.project.shows;
        let active = self.selection.show;
        if forward {
            (active + 1..shows.len()).find_map(|i| {
                shows[i]
                    .cues
                    .iter()
                    .position(|cue| !cue.disabled)
                    .map(|n| (i, n))
            })
        } else {
            (0..active).rev().find_map(|i| {
                shows[i]
                    .cues
                    .iter()
                    .rposition(|cue| !cue.disabled)
                    .map(|n| (i, n))
            })
        }
    }
}
