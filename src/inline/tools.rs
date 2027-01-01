//! Font discovery runs once, when the user opens the menu. No filesystem
//! enumeration, network requests or color-picker state per slide change.
use super::*;
use gpui_component::{
    Colorize,
    color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
    tooltip::Tooltip,
};

pub(crate) enum Tools {
    Colors {
        ink: Entity<ColorPickerState>,
        marker: Entity<ColorPickerState>,
        spacing: [Field; 3],
        _listeners: [Subscription; 2],
    },
    Fonts {
        query: Field,
        matches: Vec<SharedString>,
        _listener: Subscription,
    },
}

fn faces(names: &[SharedString], query: &str) -> Vec<SharedString> {
    let query = query.trim().to_lowercase();
    names
        .iter()
        .filter(|v| query.is_empty() || v.to_lowercase().contains(&query))
        .cloned()
        .collect()
}
pub(super) fn valid(font: &str) -> bool {
    !font.is_empty()
        && font.len() <= 128
        && !font
            .chars()
            .any(|c| c.is_control() || ";:{}\"'\\,".contains(c))
}
fn swatch(
    start: u32,
    highlight: bool,
    w: &mut Window,
    cx: &mut Context<Desk>,
) -> (Entity<ColorPickerState>, Subscription) {
    let picker = cx.new(|cx| ColorPickerState::new(w, cx));
    // Initialize the hex field now so the popover does not grow and shift
    // the palette under the pointer on its first hover.
    picker.update(cx, |state, cx| state.set_value(rgb(start), w, cx));
    let listener = cx.subscribe_in(
        &picker,
        w,
        move |desk, picker, event: &ColorPickerEvent, w, cx| {
            let Some(Tools::Colors { ink, marker, .. }) = &desk.editor.type_tools else {
                return;
            };
            if desk.page != "Edit" || picker != if highlight { marker } else { ink } {
                return;
            }
            let ColorPickerEvent::Change(Some(color)) = event else {
                return;
            };
            desk.handle(Cmd::InlinePaint(highlight, color.to_hex()), w, cx);
        },
    );
    (picker, listener)
}
impl Desk {
    pub(crate) fn typography_menu(&mut self, fonts: bool, w: &mut Window, cx: &mut Context<Self>) {
        let toggle = matches!(
            (&self.editor.type_tools, fonts),
            (Some(Tools::Colors { .. }), false) | (Some(Tools::Fonts { .. }), true)
        );
        self.editor.type_tools = None;
        if toggle {
            return;
        }
        if fonts {
            let names = self.font_choices.get_or_insert_with(|| {
                let mut names: Vec<SharedString> = w
                    .text_system()
                    .all_font_names()
                    .into_iter()
                    .filter(|n| valid(n))
                    .map(SharedString::from)
                    .collect();
                names.sort_by_cached_key(|name| name.to_lowercase());
                names.dedup_by(|x, y| x.eq_ignore_ascii_case(y));
                names
            });
            let matches = names.clone();
            let query = field("", "Search fonts", 1, w, cx);
            let listener = cx.subscribe(
                &query,
                |desk, input, e: &gpui_component::input::InputEvent, cx| {
                    if !matches!(e, gpui_component::input::InputEvent::Change) {
                        return;
                    }
                    if let Some(Tools::Fonts { query, matches, .. }) = &mut desk.editor.type_tools
                        && input == *query
                    {
                        *matches = faces(
                            desk.font_choices.as_deref().unwrap_or_default(),
                            &value(query, cx),
                        );
                        cx.notify();
                    }
                },
            );
            query.update(cx, |f, cx| f.focus(w, cx));
            self.editor.type_tools = Some(Tools::Fonts {
                query,
                matches,
                _listener: listener,
            });
        } else {
            let (ink, a) = swatch(self.editor.style.fg, false, w, cx);
            let (marker, b) = swatch(0xffcc33, true, w, cx);
            self.editor.type_tools = Some(Tools::Colors {
                ink,
                marker,
                spacing: ["Letter px", "Word px", "Line em"].map(|hint| field("", hint, 1, w, cx)),
                _listeners: [a, b],
            });
        }
    }
    pub(crate) fn font_from_list(
        &mut self,
        font: SharedString,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            matches!(&self.editor.type_tools,Some(Tools::Fonts{matches,..}) if matches.contains(&font)),
            "Font unavailable"
        );
        self.editor
            .family
            .update(cx, |s, cx| s.set_value(font, w, cx));
        self.apply_inline(&Cmd::Format("family"), w, cx)?;
        self.editor.type_tools = None;
        Ok(())
    }
    pub(crate) fn type_menu_button(&self, fonts: bool, cx: &Context<Self>) -> Stateful<Div> {
        ui::button(
            cx,
            "",
            if fonts { "▾" } else { "…" },
            Cmd::TypographyMenu(fonts),
        )
        .w(px(22.))
        .h(px(22.))
        .px_0()
        .tooltip(move |w, cx| {
            Tooltip::new(locale::tr(if fonts { "Font family" } else { "Text color" })).build(w, cx)
        })
    }
    pub(crate) fn typography_panel(&self, cx: &Context<Self>) -> Option<Div> {
        match self.editor.type_tools.as_ref()? {
            Tools::Colors {
                ink,
                marker,
                spacing,
                ..
            } => Some(
                col()
                    .flex_none()
                    .gap_1()
                    .child(
                        ColorPicker::new(ink)
                            .label(locale::tr("Text color"))
                            .anchor(Corner::TopRight),
                    )
                    .child(
                        ColorPicker::new(marker)
                            .label(locale::tr("Highlight"))
                            .anchor(Corner::TopRight),
                    )
                    .child(
                        row().flex_wrap().children(
                            [
                                ("AA", "uppercase"),
                                ("aa", "lowercase"),
                                ("Aa", "capitalize-line"),
                                ("Aa Bb", "capitalize"),
                                ("Reset case", "none"),
                            ]
                            .map(|(name, mode)| ui::button(cx, "", name, Cmd::Format(mode)).px_1()),
                        ),
                    )
                    .child(ui::button(
                        cx,
                        "",
                        "Clear highlight",
                        Cmd::InlinePaint(true, "transparent".into()),
                    ))
                    .children(
                        spacing
                            .iter()
                            .zip(["letter-spacing", "word-spacing", "line-height"])
                            .map(|(input, key)| {
                                row()
                                    .child(div().flex_1().min_w_0().child(Input::new(input)))
                                    .child(ui::button(cx, "", "Set", Cmd::Format(key)))
                            }),
                    )
                    .child(
                        row().flex_wrap().children(
                            [("Wrap", "normal"), ("No wrap", "nowrap")]
                                .map(|(label, key)| ui::button(cx, "", label, Cmd::Format(key))),
                        ),
                    ),
            ),
            Tools::Fonts { query, matches, .. } => {
                let list = uniform_list(
                    "local-fonts",
                    matches.len(),
                    cx.processor(|d, range: std::ops::Range<usize>, _, cx| {
                        let Some(Tools::Fonts { matches, .. }) = &d.editor.type_tools else {
                            return Vec::new();
                        };
                        range
                            .filter_map(|i| matches.get(i))
                            .map(|name| {
                                ui::button(cx, "", name.clone(), Cmd::LocalFont(name.clone()))
                                    .font_family(name.clone())
                                    .w_full()
                                    .justify_start()
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .h(px(150.))
                .w_full();
                Some(
                    col()
                        .flex_none()
                        .gap_1()
                        .child(Input::new(query))
                        .when(matches.is_empty(), |d| d.child(locale::tr("No results")))
                        .when(!matches.is_empty(), |d| d.child(list)),
                )
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::{faces, valid};
    #[test]
    fn local_font_filter_preserves_spelling_and_blocks_css_injection() {
        let names = ["École Sans", "A B", "Noto Sans"].map(Into::into);
        assert_eq!(faces(&names, " ÉC "), names[..1]);
        assert_eq!(faces(&names, "sans").len(), 2);
        assert!(valid("A B"));
        for raw in ["", "a;opacity:0", "a\n", "a,b", "a\\b", "a\"b"] {
            assert!(!valid(raw));
        }
    }
}
