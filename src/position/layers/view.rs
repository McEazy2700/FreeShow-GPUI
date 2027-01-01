use super::{Desk, DropAt, Moving, order::source, validate};
use crate::{Layer, V, col, locale::tr, position::writable, row, string, theme::chrome};
use gpui::{
    ClickEvent, Context, Div, FontWeight, Render, Stateful, Window, div, prelude::*, px, svg,
    uniform_list,
};
use std::sync::Arc;

const ACCENT: u32 = 0xff69b7;
const TEXT: u32 = 0xf4f5fc;
const MUTED: u32 = 0xbcbccc;
const PANEL: u32 = 0x242832;

pub(super) fn label(item: &V, layer: Option<&Layer>) -> (&'static str, &'static str, String) {
    let (icon, kind) = match string(&item["type"]) {
        _ if item["gpuiShape"].is_string() => ("draw", "Shape"),
        _ if crate::camera_item::input(item) => ("display", "Camera"),
        "table" => ("grid", "Table"),
        "chart" => ("grid", "Chart"),
        "timer" => ("timer", "Timer"),
        "clock" => ("clock", "Clock"),
        "captions" => ("text", "Captions"),
        "icon" => ("image", "Icon"),
        "variable" => ("text", "Variable"),
        "weather" => ("info", "Weather"),
        "qr_code" => ("grid", "QR code"),
        "visualizer" => ("audio", "Visualizer"),
        "metronome" => ("music", "Metronome"),
        "slide_tracker" => ("layout", "Slide tracker"),
        "events" => ("calendar", "Events"),
        _ if layer.is_some_and(|l| l.video.is_some()) => ("video", "Video"),
        _ if item["src"].is_string() => ("image", "Media"),
        _ if item["lines"].is_array() => ("text", "Text"),
        _ => ("layout", "Item"),
    };
    let path = string(&item["src"]);
    let detail = if let Some(name) = item["name"].as_str().filter(|n| !n.is_empty()) {
        name
    } else if let Some(text) = layer.map(|l| l.text.as_str()).filter(|s| !s.is_empty()) {
        text
    } else if item["gpuiShape"].is_string() {
        string(&item["gpuiShape"])
    } else if kind == "Chart" {
        string(&item["chart"]["type"])
    } else if !path.contains("://") && !path.starts_with("data:") {
        path.rsplit(['/', '\\']).next().unwrap_or("")
    } else {
        ""
    };
    // Keep per-row work small even on long imported notes and media names.
    let clean = detail
        .chars()
        .take(56)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    (icon, kind, clean)
}

fn control(id: &'static str, label: String, selected: bool) -> Stateful<Div> {
    row()
        .id(id)
        .flex_1()
        .min_w_0()
        .h(px(30.))
        .justify_center()
        .cursor_pointer()
        .rounded_sm()
        .text_size(px(13.))
        .when(selected, |d| {
            d.bg(chrome(0x171923))
                .text_color(chrome(ACCENT))
                .font_weight(FontWeight::BOLD)
        })
        .hover(|s| s.bg(chrome(0x42495a)))
        .child(div().truncate().child(label))
}

impl Render for Moving {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = if self.selection.len() > 1 {
            format!("{} layers", self.selection.len())
        } else {
            self.name.clone()
        };
        div()
            .max_w(px(220.))
            .bg(chrome(PANEL))
            .text_color(chrome(TEXT))
            .border_1()
            .border_color(chrome(ACCENT))
            .px_2()
            .py_1()
            .child(div().truncate().child(text))
    }
}

fn drop_zone(id: usize, above: bool, cx: &Context<Desk>) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .h(px(21.))
        .when_else(above, |d| d.top_0(), |d| d.bottom_0())
        .drag_over::<Moving>(move |s, _, _, _| {
            let s = if above {
                s.border_t_2()
            } else {
                s.border_b_2()
            };
            s.border_color(chrome(ACCENT))
        })
        .on_drop(cx.listener(move |d, moving: &Moving, w, cx| {
            let gap = id + usize::from(above);
            if moving.selection.contains(&id) {
                return;
            }
            cx.stop_propagation();
            if let Err(err) = d.move_layers(moving, DropAt::Gap(gap), w, cx) {
                d.status = err.to_string();
            }
            d.sync(cx);
        }))
}

impl Desk {
    pub(crate) fn layer_tabs(&self, cx: &Context<Self>) -> Div {
        let n = source(self.show(), self.cue()).len();
        let context = if self.editor.position.active() {
            "Position"
        } else if self.editor.table.is_some() {
            "Table"
        } else {
            "Text"
        };
        let tab = |id, title: String, open| {
            control(id, title, self.layer_shelf.open == open).on_click(cx.listener(
                move |d, _, w, cx| {
                    d.layer_shelf.open = open;
                    if open {
                        let item = d
                            .editor
                            .position
                            .ids
                            .first()
                            .copied()
                            .unwrap_or(d.editor.style.item);
                        d.layer_reveal(item);
                    }
                    d.editor.position.discard_pending = false;
                    w.focus(&d.focus);
                    cx.notify();
                },
            ))
        };
        row()
            .flex_1()
            .min_w_0()
            .gap_1()
            .pr_1()
            .child(tab("layer-details", tr(context).to_string(), false))
            .child(tab("layer-list", format!("{} {n}", tr("Layers")), true))
    }

    pub(crate) fn layers_panel(&self, cx: &Context<Self>) -> Div {
        let n = source(self.show(), self.cue()).len();
        let mut panel = col()
            .flex_1()
            .min_h_0()
            .bg(chrome(PANEL))
            .text_color(chrome(TEXT));
        if n == 0 {
            return panel.child(
                div()
                    .p_3()
                    .text_color(chrome(MUTED))
                    .child("This slide has no layers."),
            );
        }
        let list = uniform_list(
            "edit-layers",
            n,
            cx.processor(|d, range: std::ops::Range<usize>, _, cx| {
                let cue = d.cue();
                let items = source(d.show(), cue);
                let locked = validate(d.show(), cue).is_err();
                let selected = Arc::new(d.layer_selection());
                range
                    .filter_map(|i| {
                        let id = items.len().checked_sub(i + 1)?;
                        let item = &items[id];
                        let layer = cue
                            .layers
                            .binary_search_by_key(&id, |l| l.item)
                            .ok()
                            .map(|n| &cue.layers[n]);
                        let (icon, kind, detail) = label(item, layer);
                        let badge = if item["locked"] == true {
                            "Locked"
                        } else if locked || !writable(item) {
                            "Read only"
                        } else if item["hidden"] == true || item["disabled"] == true {
                            "Hidden"
                        } else if layer.is_none() {
                            "Inactive"
                        } else {
                            ""
                        };
                        let active = d.layer_selected(id) && badge.is_empty();
                        let title = tr(kind).to_string();
                        let moving = d.layer_drag(
                            id,
                            &selected,
                            if detail.is_empty() {
                                title.clone()
                            } else {
                                detail.clone()
                            },
                        );
                        let entry = row()
                            .id(("edit-layer", id))
                            .relative()
                            .w_full()
                            .h(px(42.))
                            .px_2()
                            .gap_2()
                            .border_b_1()
                            .border_color(chrome(0x343947))
                            .when(active, |d| {
                                d.bg(chrome(0x473048))
                                    .border_l_2()
                                    .border_color(chrome(ACCENT))
                            })
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(11.))
                                    .text_color(chrome(MUTED))
                                    .child((i + 1).to_string()),
                            )
                            .child(
                                svg()
                                    .path(format!("icons/{icon}.svg"))
                                    .size(px(15.))
                                    .flex_none()
                                    .text_color(chrome(if active { ACCENT } else { MUTED })),
                            )
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.))
                                    .line_height(px(16.))
                                    .child(div().truncate().child(title))
                                    .when(!detail.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .truncate()
                                                .text_size(px(11.))
                                                .text_color(chrome(MUTED))
                                                .child(detail),
                                        )
                                    }),
                            )
                            .when(!badge.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .text_size(px(11.))
                                        .text_color(chrome(0xe1b971))
                                        .child(tr(badge)),
                                )
                                .on_click(cx.listener(
                                    move |desk, _, w, cx| {
                                        // Never leave Delete targeting the last
                                        // editable row after a protected click.
                                        desk.clear_canvas(w);
                                        desk.status = format!("{} · {}", tr(kind), tr(badge));
                                        cx.notify();
                                    },
                                ))
                            })
                            .when(badge.is_empty(), |d| {
                                d.child(div().text_color(chrome(MUTED)).child("≡"))
                                    .cursor(gpui::CursorStyle::OpenHand)
                                    .hover(|s| s.bg(chrome(0x393f51)))
                                    .on_drag(moving, |v, _, _, cx| cx.new(|_| v.clone()))
                                    .on_click(cx.listener(
                                        move |desk, event: &ClickEvent, w, cx| {
                                            let m = event.modifiers();
                                            let toggle = m.shift || m.control || m.platform;
                                            let result = if event.click_count() == 2 && !toggle {
                                                desk.focus_layer_text(id, w, cx).map(|_| ())
                                            } else {
                                                desk.select_layer(id, toggle, w, cx)
                                            };
                                            desk.status = result
                                                .err()
                                                .map(|e| e.to_string())
                                                .unwrap_or_default();
                                            desk.sync(cx);
                                        },
                                    ))
                            })
                            .child(drop_zone(id, true, cx))
                            .child(drop_zone(id, false, cx));
                        Some(entry)
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.layer_shelf.scroll.clone())
        .flex_1()
        .min_h_0();
        panel = panel.child(list);
        let move_button = |id, title: &'static str, target| {
            control(id, tr(title).to_string(), false).on_click(cx.listener(move |d, _, w, cx| {
                let selected = Arc::new(d.layer_selection());
                if let Some(&first) = selected.first() {
                    let moving = d.layer_drag(first, &selected, String::new());
                    if let Err(err) = d.move_layers(&moving, target, w, cx) {
                        d.status = err.to_string();
                    }
                } else {
                    d.status = "Select a layer first".into();
                }
                d.sync(cx);
            }))
        };
        panel
            .child(
                row()
                    .flex_none()
                    .px_1()
                    .gap_1()
                    .bg(chrome(0x303544))
                    .child(move_button("layer-front", "Front", DropAt::Front))
                    .child(move_button("layer-forward", "↑", DropAt::Forward))
                    .child(move_button("layer-backward", "↓", DropAt::Backward))
                    .child(move_button("layer-back", "Back", DropAt::Back)),
            )
            .child(
                div()
                    .flex_none()
                    .p_2()
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .text_color(chrome(MUTED))
                    .child("Drag to reorder. Ctrl-click to group. Double-click text to edit."),
            )
    }
}
