mod badges;
use super::*;
use crate::locale::tr;
use gpui_component::tooltip::Tooltip;

const PANEL: u32 = 0x242832;
const LIGHT: u32 = 0x2f3542;
const DARK: u32 = 0x191923;
const TEXT: u32 = 0xf0f0ff;
const PINK: u32 = 0xf0008c;
const MUTED: u32 = 0xbcbccc;
const RED: u32 = 0x752737;
const PALETTE: [u32; 7] = [
    0xffffff, 0xffcf51, 0xff426d, 0x9e7bff, 0x63bbff, 0x4de6b3, 0x090918,
];

fn icon(name: &str, n: f32, c: u32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(n))
        .flex_none()
        .text_color(theme::chrome(c))
}
pub(super) fn button(
    cx: &Context<Desk>,
    symbol: &str,
    label: impl crate::locale::ButtonLabel,
    cmd: Cmd,
) -> Stateful<Div> {
    let label = label.localized();
    let key = SharedString::from(format!("{cmd:?}-{label}-{symbol}"));
    row()
        .id(key)
        .justify_center()
        .h(px(30.))
        .px_2()
        .gap_2()
        .cursor_pointer()
        .flex_none()
        .hover(|s| s.bg(theme::hover(false)))
        .active(|s| s.bg(theme::hover(true)))
        .when(!symbol.is_empty(), |d| d.child(icon(symbol, 16., PINK)))
        .when(!label.is_empty(), |d| {
            d.child(div().min_w_0().truncate().child(label))
        })
        .on_click(cx.listener(move |d, e, w, cx| {
            if let Cmd::Select(i) = &cmd {
                d.project_click(*i, e, w, cx);
            } else {
                d.handle(cmd.clone(), w, cx);
            }
        }))
}
fn title(text: &'static str) -> Div {
    div()
        .font_weight(FontWeight::BOLD)
        .text_color(crate::theme::chrome(0xff54b0))
        .py_1()
        .child(tr(text))
}
fn bar() -> Div {
    row()
        .bg(crate::theme::chrome(DARK))
        .flex_none()
        .justify_between()
}
fn spacer() -> Div {
    div().flex_1()
}
fn input(f: &Field) -> Input {
    Input::new(f)
}

#[derive(Clone)]
struct DragShow(sections::Token, String);
#[derive(Clone)]
struct DragSlide(usize, String);
fn ghost(name: &str) -> Div {
    row()
        .px_3()
        .h(px(34.))
        .bg(crate::theme::chrome(DARK))
        .border_1()
        .border_color(crate::theme::chrome(PINK))
        .text_color(crate::theme::chrome(TEXT))
        .child(name.to_owned())
}
impl Render for DragShow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        ghost(&self.1)
    }
}
impl Render for DragSlide {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        ghost(&self.1)
    }
}

impl Desk {
    fn top(&self, side: f32, width: f32, cx: &Context<Self>) -> Div {
        let mut top = row()
            .h(px(54.))
            .bg(crate::theme::chrome(LIGHT))
            .flex_none()
            .child(
                row()
                    .w(px(side))
                    .justify_center()
                    .text_size(px(28.))
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_color(crate::theme::chrome(PINK))
                    .child("FreeShow"),
            )
            .child(spacer());
        for (name, svg) in [
            ("Show", "show"),
            ("Edit", "edit"),
            ("Calendar", "calendar"),
            ("Draw", "draw"),
            ("Stage", "stage"),
        ] {
            let on = self.welcome.guide_page(self.page) == name;
            top = top.child(
                button(cx, "", "", Page(name))
                    .h_full()
                    .px(px(if width < 1110. { 5. } else { 10. }))
                    .when(on, |d| d.bg(crate::theme::chrome(DARK)))
                    .child(icon(svg, 25., if on { TEXT } else { PINK }))
                    .when_else(
                        self.prefs.labels_disabled,
                        |b| b.tooltip(move |w, cx| Tooltip::new(tr(name)).build(w, cx)),
                        |b| b.child(tr(name)),
                    ),
            );
        }
        let top = self.welcome.guide_track(top, welcome::Track::Top);
        top.child(spacer()).child(
            row()
                .w(px(side))
                .justify_end()
                .child(
                    button(cx, "", "", Page("Settings"))
                        .h_full()
                        .py_3()
                        .child(icon(
                            "settings",
                            24.,
                            if self.page == "Settings" { TEXT } else { PINK },
                        )),
                )
                .child(
                    button(cx, "", "", ToggleOutput(false))
                        .py_3()
                        .h_full()
                        .px_4()
                        .border_b_2()
                        .border_color(crate::theme::chrome(PINK))
                        .when(self.outputs[0].is_some(), |d| d.bg(rgb(RED)))
                        .child(icon("outputs", 25., TEXT)),
                ),
        )
    }
    fn left(&self, side: f32, cx: &Context<Self>) -> Div {
        let p = self.project();
        let pane = col()
            .w(px(side))
            .h_full()
            .bg(crate::theme::chrome(LIGHT))
            .overflow_hidden()
            .flex_none();
        if self.page == "Edit" {
            let list = uniform_list(
                "editing-list",
                self.show().cues.len(),
                cx.processor(|d, range: std::ops::Range<usize>, _, cx| {
                    range
                        .take_while(|&i| i < d.show().cues.len())
                        .map(|i| {
                            let c = &d.show().cues[i];
                            button(cx, "", format!("{}   {}", i + 1, c.group), Take(i))
                                .w_full()
                                .justify_start()
                                .text_color(rgb(c.accent))
                                .when(i == d.selection.cue, |v| v.bg(crate::theme::chrome(DARK)))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1();
            return pane
                .child(
                    bar()
                        .child(button(cx, "back", tr("Show"), Page("Show")))
                        .child(button(cx, "add", tr("Slide"), Add)),
                )
                .child(list)
                .child(
                    bar()
                        .child(button(cx, "up", "", Shift(-1)))
                        .child(button(cx, "down", "", Shift(1)))
                        .child(button(cx, "duplicate", "", Duplicate))
                        .child(button(cx, "delete", "", Delete)),
                );
        }
        if self.project_home_visible() || self.welcome.guide_projects() {
            return self.project_home(pane, cx);
        }
        let list = uniform_list(
            "order",
            self.order.rows.len(),
            cx.processor(|d, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|r| {
                        use sections::Row;
                        // A project can be replaced between a uniform list's
                        // measurement and its visible-range callback.
                        let Some(entry) = d.order.rows.get(r) else {
                            return row().h(px(30.));
                        };
                        let i = match entry {
                            Row::Show(i) => *i,
                            Row::Section {
                                index,
                                name,
                                background,
                                closed,
                            } => {
                                return row().w_full().h(px(30.)).bg(rgb(*background)).child(
                                    button(
                                        cx,
                                        if *closed { "next" } else { "down" },
                                        name.clone(),
                                        Fold(*index),
                                    )
                                    .h_full()
                                    .w_full()
                                    .font_weight(FontWeight::BOLD),
                                );
                            }
                        };
                        let Some(s) = d.project().shows.get(i) else {
                            return row().h(px(30.));
                        };

                        let token = d.order.token(i, s);
                        let drop_target = token.clone();
                        let active = d.selection.show == i;
                        row().w_full().h(px(30.)).child(
                            button(
                                cx,
                                if s.cues.len() > 3 { "music" } else { "project" },
                                if context_menu::played(d.project(), s) {
                                    format!("✓  {}", s.name())
                                } else {
                                    s.name().to_owned()
                                },
                                Select(i),
                            )
                            .w_full()
                            .h(px(30.))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |d, event, w, cx| {
                                    d.open_context(context_menu::Target::Show(i), event, w, cx)
                                }),
                            )
                            .on_drag(
                                DragShow(token.clone(), s.name().to_owned()),
                                |info, _, _, cx| cx.new(|_| info.clone()),
                            )
                            .drag_over::<catalog::drawer::Dragging>(|s, _, _, _| {
                                s.border_t_2().border_color(theme::chrome(PINK))
                            })
                            .on_drop(cx.listener(
                                move |d, drag: &catalog::drawer::Dragging, w, cx| {
                                    d.handle(
                                        Pool(catalog::drawer::Action::Drop(
                                            drag.0,
                                            drag.1,
                                            drop_target.clone(),
                                        )),
                                        w,
                                        cx,
                                    )
                                },
                            ))
                            .drag_over::<DragShow>(|s, _, _, _| {
                                s.bg(crate::theme::chrome(DARK))
                                    .border_color(crate::theme::chrome(PINK))
                            })
                            .on_drop(cx.listener(move |d, row: &DragShow, w, cx| {
                                d.handle(
                                    ProjectRows(sections::Action::Drop(
                                        row.0.clone(),
                                        token.clone(),
                                    )),
                                    w,
                                    cx,
                                )
                            }))
                            .gap_3()
                            .justify_start()
                            .border_1()
                            .border_color(crate::theme::chrome(if active { PINK } else { LIGHT }))
                            .when(active, |x| x.bg(crate::theme::chrome(DARK)))
                            .when(d.order.marked(i), |x| {
                                x.bg(crate::theme::chrome(0x254760))
                                    .border_color(crate::theme::chrome(0x67dcff))
                            })
                            .when(
                                d.screen
                                    .position
                                    .as_ref()
                                    .is_some_and(|(key, _)| *key == s.key),
                                |x| x.child(spacer()).child(icon("show", 14., TEXT)),
                            ),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.order.scroll.clone())
        .flex_1();
        pane.child(
            bar()
                .child(if self.welcome.guide_page(self.page) == "Show" {
                    button(
                        cx,
                        "back",
                        "",
                        Organize(organization::Action::Home(organization::Nav::Show)),
                    )
                } else {
                    button(cx, "folder", "", Open("Project"))
                })
                .child(
                    button(cx, "", p.name.clone(), Drawer("Calendar"))
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::BOLD),
                )
                .child(button(cx, "add", "", New)),
        )
        .child(list)
        .child(if self.order.has_marks() {
            self.row_toolbar(cx)
        } else {
            bar()
                .child(button(cx, "up", "", Sort(-1)))
                .child(button(cx, "down", "", Sort(1)))
                .child(button(cx, "import", "", Open("Shows")))
                .child(button(cx, "delete", "", Remove))
        })
    }
    fn grid(&self, width: f32, cx: &Context<Self>) -> Div {
        let cols = self.project().cols;
        use views::Mode;
        let mode = self.prefs.mode;
        let cw = ((width - 8.) / if mode.tiled() { cols as f32 } else { 1. }).floor();
        let tw = cw - 10.;
        let list = uniform_list(
            "slides",
            self.rows.len(),
            cx.processor(move |d, range: std::ops::Range<usize>, _, cx| {
                let mut grid = dynamic::Grid::new(d.project(), d.selection.show);
                range
                    .map(|r| {
                        let height = match mode {
                            Mode::Simple => tw * 9. / 16. + 14.,
                            Mode::List => 132.,
                            Mode::Lyrics => 114.,
                            Mode::Text => 54.,
                            _ => tw * 9. / 16. + 36.,
                        };
                        let mut line = row().pl(px(4.)).h(px(height));
                        for &n in d.rows.row(r) {
                            if n >= d.show().cues.len() {
                                continue;
                            }
                            let resolved = grid.resolve(n, Some(d));
                            let cue = resolved.as_ref().unwrap_or(&d.show().cues[n]);
                            let active = d.screen.position.as_ref().is_some_and(|(k, i)| {
                                k == &d.show().key
                                    && (*i == n
                                        || (mode == Mode::Groups
                                            && d.show()
                                                .cues
                                                .get(*i)
                                                .is_some_and(|live| live.index == cue.index)))
                            });
                            let marked = d.marks.contains(n);
                            let (label, accent) = d.group_caption(n);
                            let caption = row()
                                .w(px(tw))
                                .h(px(24.))
                                .bg(if d.prefs.full_colors {
                                    rgb(accent)
                                } else {
                                    crate::theme::chrome(0x161620)
                                })
                                .border_b_2()
                                .border_color(rgb(accent))
                                .text_color(rgb(if d.prefs.full_colors {
                                    badges::contrast(accent)
                                } else {
                                    accent
                                }))
                                .text_size(px(12.))
                                .font_weight(FontWeight::BOLD)
                                .px_1()
                                .when(cue.child, |r| {
                                    r.child(div().w(px(3.)).h(px(14.)).mr_1().bg(rgb(
                                        if d.prefs.full_colors {
                                            badges::contrast(accent)
                                        } else {
                                            accent
                                        },
                                    )))
                                })
                                .child(
                                    div()
                                        .text_color(if d.prefs.full_colors {
                                            rgb(badges::contrast(accent))
                                        } else {
                                            theme::chrome(MUTED)
                                        })
                                        .child((n + 1).to_string()),
                                )
                                .child(
                                    div().flex_1().text_center().truncate().child(label.clone()),
                                );
                            let caption = d.caption_flags(caption, n, tw, cx);
                            line = line.child(
                                col()
                                    .id(("slide", n))
                                    .w(px(cw))
                                    .p(px(3.))
                                    .border_2()
                                    .border_color(crate::theme::chrome(if active {
                                        PINK
                                    } else if marked {
                                        0x67dcff
                                    } else {
                                        DARK
                                    }))
                                    .cursor_pointer()
                                    .hover(|b| b.bg(crate::theme::chrome(LIGHT)))
                                    .when(cue.disabled, |v| v.opacity(0.4))
                                    .when(mode.tiled(), |v| {
                                        v.child(slide(Some(cue), tw, false, false, &d.fonts)).child(
                                            if mode == Mode::Simple {
                                                div().h(px(2.)).w_full().bg(rgb(accent))
                                            } else {
                                                caption
                                            },
                                        )
                                    })
                                    .when(!mode.tiled(), |v| {
                                        v.bg(crate::theme::chrome(PANEL)).child(
                                            row()
                                                .h(px(height - 12.))
                                                .gap_3()
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .w(px(92.))
                                                        .flex_none()
                                                        .text_color(rgb(accent))
                                                        .truncate()
                                                        .child(format!("{}  {}", n + 1, label)),
                                                )
                                                .when(mode == Mode::List, |r| {
                                                    r.child(slide(
                                                        Some(cue),
                                                        170.,
                                                        false,
                                                        false,
                                                        &d.fonts,
                                                    ))
                                                })
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .text_size(px(if mode == Mode::Lyrics {
                                                            20.
                                                        } else {
                                                            15.
                                                        }))
                                                        .line_height(px(if mode == Mode::Lyrics {
                                                            24.
                                                        } else {
                                                            18.
                                                        }))
                                                        .child(if mode == Mode::Text {
                                                            cue.text.replace('\n', "  •  ").into()
                                                        } else {
                                                            cue.text.clone()
                                                        }),
                                                ),
                                        )
                                    })
                                    .relative()
                                    .when(mode.tiled() && mode != Mode::Simple, |v| {
                                        v.children(d.slide_flags(n, tw, cx))
                                    })
                                    .when(marked, |v| {
                                        v.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .right_0()
                                                .bg(rgb(0x67dcff))
                                                .text_color(rgb(0x131621))
                                                .px_1()
                                                .font_weight(FontWeight::BOLD)
                                                .child("✓"),
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |d, event, w, cx| {
                                            d.open_context(
                                                context_menu::Target::Slide(n),
                                                event,
                                                w,
                                                cx,
                                            )
                                        }),
                                    )
                                    .on_drag(DragSlide(n, cue.group.clone()), |info, _, _, cx| {
                                        cx.new(|_| info.clone())
                                    })
                                    .drag_over::<DragSlide>(|s, _, _, _| {
                                        s.border_color(crate::theme::chrome(TEXT))
                                    })
                                    .on_drop(cx.listener(move |d, slide: &DragSlide, w, cx| {
                                        d.handle(Reorder(slide.0, n), w, cx)
                                    }))
                                    .on_click(cx.listener(move |d, e: &ClickEvent, w, cx| {
                                        d.grid_click(n, e, w, cx)
                                    })),
                            );
                        }
                        line
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.grid.clone())
        .size_full();
        let mut tabs = row().id("layouts").min_w_0().flex_1().overflow_x_scroll();
        for (key, l) in self.show().data["layouts"].as_object().unwrap() {
            tabs = tabs.child(
                button(cx, "", string(&l["name"]).to_owned(), Layout(key.clone()))
                    .px_3()
                    .when(key == self.show().layout(), |b| {
                        b.bg(crate::theme::chrome(DARK))
                    }),
            );
        }
        let grid = col()
            .size_full()
            .bg(crate::theme::chrome(DARK))
            .child(div().pt_1().flex_1().min_h_0().child(list));
        if self.marks.active() {
            return grid.child(self.selection_bar(cx));
        }
        grid.child(
            row()
                .h(px(36.))
                .flex_none()
                .bg(crate::theme::chrome(LIGHT))
                .child(tabs)
                .child(button(cx, "add", "", AddLayout))
                .child(button(
                    cx,
                    "text",
                    if width >= 600. { "Quick edit" } else { "" },
                    Quick(quickedit::Action::Open(false)),
                ))
                .child(
                    button(cx, "grid", mode.label(), ViewMode(mode.next()))
                        .border_l_1()
                        .border_color(crate::theme::chrome(DARK)),
                )
                .child(button(cx, "remove", "", Zoom(1)))
                .child(button(cx, "add", "", Zoom(-1)))
                .child(
                    div()
                        .px_2()
                        .text_color(crate::theme::chrome(MUTED))
                        .child(format!("{}%", 100 / cols)),
                ),
        )
    }
    fn right(&self, side: f32, cx: &Context<Self>) -> Div {
        let s = self.show();
        let mut nav = row().justify_around();
        for (i, c, on) in [
            ("previousFull", Move(-99), false),
            ("previous", Move(-1), false),
            (
                if self.locked { "locked" } else { "unlocked" },
                Lock,
                self.locked,
            ),
            ("refresh", Loop, self.cycle),
            ("next", Move(1), false),
            ("nextFull", Move(99), false),
        ] {
            nav = nav.child(button(cx, i, "", c).when(on, |d| d.bg(crate::theme::chrome(DARK))));
        }
        let mut clear = bar();
        for (i, t) in [
            ("image", "Media"),
            ("text", "Text"),
            ("overlays", "Overlays"),
            ("audio", "Audio"),
            ("timer", "Timer"),
        ] {
            clear = clear.child(button(cx, i, "", Clear(t)).flex_1().when(
                (t == "Text" && self.screen.hide_text) || (t == "Media" && self.screen.hide_bg),
                |v| v.bg(rgb(RED)),
            ));
        }
        let mut right = col()
            .w(px(side))
            .h_full()
            .flex_none()
            .bg(crate::theme::chrome(LIGHT))
            .child(self.scene_monitor(side, cx))
            .when(self.screen.scenes.active(), |v| {
                v.child(
                    row()
                        .flex_none()
                        .justify_between()
                        .child(button(cx, "", "Scenes", Page("Scenes")))
                        .child(button(
                            cx,
                            "stop",
                            "Clear scenes",
                            Scene(scenes::Action::Clear(None)),
                        )),
                )
            })
            .child(nav)
            .child(
                button(
                    cx,
                    "",
                    if self.prefs.labels_disabled {
                        "×".to_owned()
                    } else {
                        format!("×   {}", tr("Clear all"))
                    },
                    Clear("All"),
                )
                .when(self.prefs.labels_disabled, |b| {
                    b.tooltip(|w, cx| Tooltip::new(tr("Clear all")).build(w, cx))
                })
                .bg(rgb(RED))
                .font_weight(FontWeight::BOLD),
            )
            .child(clear)
            .child(
                row()
                    .h(px(38.))
                    .flex_none()
                    .justify_between()
                    .px_2()
                    .text_color(crate::theme::chrome(MUTED))
                    .when_else(
                        self.page == "Edit",
                        |d| d.child(self.layer_tabs(cx)),
                        |d| d.child(div().flex_1().truncate().child(s.name().to_owned())),
                    )
                    .when_some(
                        self.screen.reveal.as_ref().filter(|_| self.page != "Edit"),
                        |d, r| {
                            let (i, n) = r.progress();
                            d.child(format!("Reveal {i}/{n}  "))
                        },
                    )
                    .child(format!("{}/{}", self.selection.cue + 1, s.cues.len())),
            );
        right = self
            .welcome
            .guide_track(right, welcome::Track::Preview(self.screen.scenes.active()));
        if self.page == "Edit" {
            if self.layer_shelf.open {
                return right.child(self.layers_panel(cx));
            }
            let e = &self.editor;
            if e.position.active() {
                let [x, y, w, h] = e.group_bounds();
                let n = e.position.ids.len();
                return right.child(col().id("position-tools").overflow_y_scroll().p_3().gap_2()
                    .child(title("Position"))
                    .child(format!("{n} selected"))
                    .child(format!("X {x:.0}   Y {y:.0}"))
                    .child(format!("{w:.0} × {h:.0}"))
                    .child("Drag to move. Resize with any of the pink handles.")
                    .child("Shift- or Ctrl-click to select. Shift-drag snaps to a grid or keeps the aspect ratio. Alt disables guides. Ctrl resizes from center.")
                    .child(self.align_controls(cx))
                    .child(button(cx,"","Text controls",Position("text")))
                    .when(e.position.changed(),|v|v.child(button(cx,"undo","Reset positions",Position("reset"))))
                    .when(n==1,|v|v.child(self.image_crops(cx))));
            }
            if e.table.is_some() {
                return right.child(
                    col()
                        .id("table-tools")
                        .overflow_y_scroll()
                        .p_3()
                        .gap_2()
                        .child(self.table_tools(cx)),
                );
            }
            return right.child(
                col()
                    .id("format")
                    .overflow_y_scroll()
                    .p_3()
                    .gap_2()
                    .child(title("Text"))
                    .child(
                        row()
                            .child(button(cx, "bold", "", Format("bold")))
                            .child(button(cx, "italic", "", Format("italic")))
                            .child(button(cx, "remove", "", Format("-")))
                            .child(format!("{}", e.style.size))
                            .child(button(cx, "add", "", Format("+"))),
                    )
                    .child(
                        row().children(
                            [
                                ("alignLeft", "left"),
                                ("alignCenter", "center"),
                                ("alignRight", "right"),
                            ]
                            .map(|(i, f)| {
                                button(cx, i, "", Format(f))
                                    .when(e.style.align == f, |b| b.bg(crate::theme::chrome(DARK)))
                            }),
                        ),
                    )
                    .child(row().gap_1().children(
                        PALETTE.map(|c| button(cx, "", "", Color(c)).bg(rgb(c)).size(px(21.)).px_0()),
                    ).child(self.type_menu_button(false,cx)))
                    .child(row().gap_1().child(button(cx,"","Underline",Format("underline")).px_1()).child(button(cx,"","Strike",Format("strike")).px_1()))
                    .child(row().child(div().min_w_0().flex_1().child(input(&e.family))).child(self.type_menu_button(true,cx)).child(button(cx,"","Set",Format("family"))))
                    .children(self.typography_panel(cx))
                    .child(row().child(div().min_w_0().flex_1().child(input(&e.points))).child(button(cx,"","Set",Format("points"))))
                    .child(div().text_size(px(11.)).child("Select words to style them, or leave the selection empty to style the whole box."))
                    .child(self.shape_controls(cx))
                    .child(title("Position"))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(crate::theme::chrome(MUTED))
                            .child({
                                let [x, y, w, h] = e.group_bounds();
                                format!("X {x:.0}   Y {y:.0}    {w:.0} × {h:.0}")
                            }),
                    )
                    .child(row().children(
                        ["Top", "Center", "Bottom"].map(|p| button(cx, "", p, Position(p)).px_1()),
                    ))
                    .child(title("Clock and QR code"))
                    .child(
                        row()
                            .child(button(cx, "", tr("Digital"), Widget("digital")))
                            .child(button(cx, "", tr("Analog"), Widget("analog"))),
                    )
                    .child(input(&self.code))
                    .child(button(cx, "add", tr("QR code"), Widget("qr_code")))
                    .children(
                        self.cue()
                            .layers
                            .iter()
                            .filter(|l| matches!(l.widget.as_deref(),Some(widget::Widget::Code{..}|widget::Widget::Hands(_)|widget::Widget::Clock(..))))
                            .map(|l| {
                                let label = if matches!(
                                    l.widget.as_deref(),
                                    Some(widget::Widget::Code { .. })
                                ) {
                                    "Remove QR code"
                                } else {
                                    "Remove clock"
                                };
                                button(cx, "delete", label, RemoveWidget(l.item))
                            }),
                    )
                    .child(self.symbol_tools(cx))
                    .child(self.visualizer_tools(cx))
                    .child(self.captions_tools(cx))
                    .child(self.indicator_controls(cx))
                    .child(self.metronome_tools(cx))
                    .child(self.weather_tools(cx))
                    .child(self.chart_tools(cx))
                    .child(self.camera_boxes(cx))
                    .child(self.image_crops(cx))
                    .child(title("Text box delay (seconds)"))
                    .child(
                        row()
                            .gap_2()
                            .child(tr("In"))
                            .child(div().flex_1().child(input(&e.item_delays[0])))
                            .child(tr("Out"))
                            .child(div().flex_1().child(input(&e.item_delays[1]))),
                    )
                    .child(self.animation_tools(cx))
                    .child(title("Reveal"))
                    .child(
                        row()
                            .child(button(cx, "", "On click", Format("click")).when(
                                e.style.click_reveal,
                                |b| {
                                    b.bg(crate::theme::chrome(PINK))
                                        .text_color(crate::theme::accent_text())
                                },
                            ))
                            .child(button(cx, "", "By line", Format("line")).when(
                                e.style.line_reveal,
                                |b| {
                                    b.bg(crate::theme::chrome(PINK))
                                        .text_color(crate::theme::accent_text())
                                },
                            )),
                    )
                    .child(title("Slide media"))
                    .child(
                        row()
                            .gap_1()
                            .child(button(cx, "media", tr("Media"), Drawer("Media")))
                            .child(button(cx, "audio", tr("Audio"), Drawer("Audio"))),
                    )
                    .when_some(e.cue.motion.as_ref(), |d, clip| {
                        d.child(
                            div().w_full().truncate().child(
                                clip.path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .to_string(),
                            ),
                        )
                        .child(
                            row()
                                .gap_1()
                                .child(button(
                                    cx,
                                    "",
                                    if clip.muted { "Unmute" } else { "Mute" },
                                    Attach(bindings::Binding::Muted),
                                ))
                                .child(button(
                                    cx,
                                    "",
                                    if clip.repeat { "Loop on" } else { "Loop off" },
                                    Attach(bindings::Binding::Loop),
                                )),
                        )
                    })
                    .when_some(crate::actions::Actions::read(s, &e.cue).audio, |d, path| {
                        d.child(
                            button(
                                cx,
                                "delete",
                                path.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .to_string(),
                                Attach(bindings::Binding::Audio(None)),
                            )
                            .justify_start(),
                        )
                    })
                    .child(
                        button(
                            cx,
                            "next",
                            "Next after media",
                            Attach(bindings::Binding::Advance),
                        )
                        .when(
                            crate::actions::Actions::read(s, &e.cue).next_after_media,
                            |d| {
                                d.bg(crate::theme::chrome(PINK))
                                    .text_color(crate::theme::accent_text())
                            },
                        ),
                    )
                    .child(self.filter_controls(cx))
                    .child(title("Auto-advance (seconds)"))
                    .child(input(&e.seconds))
                    .children(e.transitions.iter().enumerate().map(|(i, t)| {
                        let cmd = |k| TransitionEdit(i == 1, k);
                        col()
                            .gap_1()
                            .flex_none()
                            .child(title(if i == 1 {
                                "Media transition"
                            } else {
                                "Text transition"
                            }))
                            .child(
                                row()
                                    .child(
                                        button(cx, "", t.kind, cmd("type"))
                                            .bg(crate::theme::chrome(DARK)),
                                    )
                                    .child(button(cx, "", t.easing, cmd("ease"))),
                            )
                            .when(t.kind != "none", |d| {
                                d.child(
                                    row()
                                        .child(button(cx, "remove", "", cmd("faster")))
                                        .child(format!("{} ms", t.duration))
                                        .child(button(cx, "add", "", cmd("slower"))),
                                )
                                .child(button(
                                    cx,
                                    "",
                                    format!("In offset  {}%", t.offset),
                                    cmd("offset"),
                                ))
                            })
                            .when(t.kind == "slide", |d| {
                                d.child(button(
                                    cx,
                                    "",
                                    t.direction.replace('_', " → "),
                                    cmd("direction"),
                                ))
                            })
                    }))
                    .child(title("Author"))
                    .child(input(&e.author)),
            );
        }
        if self.focus_active() {
            return self.focus_sidebar(right, cx);
        }
        let mut tabs = row()
            .bg(crate::theme::chrome(PANEL))
            .flex_wrap()
            .flex_none();
        for (i, t) in [
            ("groups", "Groups"),
            ("layout", "Layout"),
            ("media", "Media"),
            ("meta", "Metadata"),
            ("notes", "Notes"),
        ] {
            tabs = tabs.child(
                button(cx, i, tr(t), Tool(t))
                    .h(px(27.))
                    .px_1()
                    .text_size(px(12.))
                    .w(relative(if t == "Notes" { 1. } else { 0.5 }))
                    .when(t == self.tool, |v| v.bg(crate::theme::chrome(DARK))),
            );
        }
        right = right.child(tabs);
        let mut content = col().id("tools").overflow_y_scroll().flex_1().p_2();
        match self.tool {
            "Groups" => {
                let mut global = col()
                    .id("global-slide-groups")
                    .overflow_y_scroll()
                    .flex_1()
                    .h_full()
                    .gap_1()
                    .text_center()
                    .child(title("Global"));
                let current = col()
                    .flex_1()
                    .h_full()
                    .text_center()
                    .child(title("Current"))
                    .child(
                        uniform_list(
                            "group-list",
                            s.groups.len(),
                            cx.processor(|d, range: std::ops::Range<usize>, _, cx| {
                                range
                                    .map(|i| {
                                        let n = d.show().groups[i];
                                        let (label, color) = d.group_caption(n);
                                        col().w_full().h(px(29.)).child(
                                            button(cx, "", label, Take(n))
                                                .w_full()
                                                .bg(crate::theme::chrome(DARK))
                                                .h(px(25.))
                                                .text_color(rgb(color))
                                                .border_b_1()
                                                .border_color(rgb(color)),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .flex_1(),
                    );
                for g in &self.groups.rules.groups {
                    let c = g.rgb();
                    global = global.child(
                        button(cx, "", g.label(), Group(g.id.clone()))
                            .bg(crate::theme::chrome(DARK))
                            .h(px(25.))
                            .text_color(rgb(c))
                            .border_b_1()
                            .border_color(rgb(c)),
                    );
                }
                return right.child(
                    row()
                        .min_h_0()
                        .flex_1()
                        .p_2()
                        .overflow_hidden()
                        .items_start()
                        .gap_3()
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .child(current)
                        .child(global),
                );
            }
            "Notes" => {
                content = content
                    .child(title("Speaker notes"))
                    .child(self.cue().notes.clone())
                    .child(button(cx, "edit", tr("Edit"), Page("Edit")))
            }
            "Media" => {
                content = content
                    .child(button(cx, "image", "Select background", Drawer("Media")))
                    .child(button(cx, "close", "Remove image", Image(None)))
            }
            "Metadata" => {
                if let Some(meta) = s.data["meta"].as_object() {
                    for (k, v) in meta {
                        content = content
                            .child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(crate::theme::chrome(0xff54b0))
                                    .py_1()
                                    .child(k.clone()),
                            )
                            .child(string(v).to_owned());
                    }
                }
                content = content.child(button(cx, "edit", "Edit details", Page("Edit")));
            }
            _ => {
                content = content.child(title("Repeat group")).child(
                    row()
                        .child(button(cx, "up", "", Shift(-1)))
                        .child(button(cx, "down", "", Shift(1)))
                        .child(button(cx, "delete", "", Delete)),
                );
                for n in &s.groups {
                    let c = &s.cues[*n];
                    content = content
                        .child(button(cx, "add", c.group.clone(), Repeat(c.index)).justify_start());
                }
            }
        }
        right.child(content)
    }
    fn center(&self, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let main = col().size_full().bg(crate::theme::chrome(DARK));
        match self.welcome.guide_page(self.page) {
            "Show" if self.focus_active() => self.focus_panel(main, width, cx),
            "Calendar" | "Timers" => self.planning_panel(main, width, cx),
            "Slide image" => self.slide_image_panel(main, width, height, cx),
            "Scenes" => self.scenes_panel(main, width, cx),
            "Replace" => self.replace_panel(main, cx),
            "Quick" => self.quick_panel(main, width, cx),
            "Groups" => self.groups_panel(main, cx),
            "Organize" => self.organization_panel(main, cx),
            "Library" => self.catalog_panel(main, cx),
            "Edit" => self.edit_panel(main, width, cx),
            "Stage" => self.stage_panel(main, width, height, cx),
            "Draw" => self.draw_panel(main, width, height, cx),
            "Controls" => self.controls_panel(main, cx),
            "Spotify" => self.spotify_panel(main, cx),
            "Streams" => self.streams_panel(main, cx),
            "Playlists" => self.playlists_panel(main, cx),
            "API" => self.api_panel(main, cx),
            "Services" => self.services_panel(main, cx),
            "S3" => self.s3_panel(main, cx),
            "Chat" => self.chat_panel(main, cx),
            "OBS" => self.obs_panel(main, cx),
            "Camera" => self.camera_panel(main, width, height, cx),
            "Microphone" => self.microphone_panel(main, cx),
            "Icecast" => self.icecast_panel(main, cx),
            "RTMP" => self.rtmp_panel(main, cx),
            "Captions" => self.caption_panel(main, cx),
            "Action history" => self.action_history_panel(main, cx),
            "Actions" => self.macros_panel(main, cx),
            "Timeline" => self.timeline_panel(main, width, cx),
            "Shortcuts" => self.shortcuts_panel(main, cx),
            "Record" => self.recording_panel(main, cx),
            "Broadcast" => self.broadcast_panel(main, cx),
            "Routing" => self.routing_panel(main, cx),
            "Usage" => self.usage_panel(main, cx),
            "General" => self.general_panel(main, cx),
            "Settings" => self.settings_panel(main, cx),
            "Interaction" => self.interaction_panel(main, cx),
            "Feeds" => self.text_feed_panel(main, cx),
            "Performance" => self.performance_panel(main, width, cx),
            "Profiles" => self.profiles_panel(main, cx),
            "Themes" => self.themes_panel(main, cx),
            "Language" => main.child(
                col()
                    .size_full()
                    .id("languages")
                    .overflow_y_scroll()
                    .p_3()
                    .gap_3()
                    .child(
                        row()
                            .gap_2()
                            .child(button(cx, "back", tr("Settings"), Page("Settings")))
                            .child(title("Language"))
                            .child(self.welcome_settings(cx)),
                    )
                    .child(
                        row().flex_wrap().gap_1().children(
                            locale::choices()
                                .iter()
                                .enumerate()
                                .map(|(i, (code, name))| {
                                    button(cx, "", name.clone(), Language(i))
                                        .justify_start()
                                        .w(px(165.))
                                        .bg(crate::theme::chrome(if locale::selected(code) {
                                            PINK
                                        } else {
                                            LIGHT
                                        }))
                                }),
                        ),
                    )
                    .child("Missing translations use English."),
            ),
            "Help" => self.help_panel(main, cx),
            _ => self.grid(width, cx),
        }
    }
    fn chart_tools(&self, cx: &Context<Self>) -> Div {
        let buttons = |index| {
            row().children([("Bar", "bar"), ("Line", "line"), ("Pie", "pie")].map(
                |(label, kind)| {
                    button(cx, "", label, Cmd::Chart(index, kind))
                        .flex_1()
                        .px_1()
                        .bg(theme::chrome(LIGHT))
                },
            ))
        };
        col()
            .gap_1()
            .child(title("Charts"))
            .child(
                div()
                    .text_size(px(12.))
                    .child("Enter Label: 30 or paste columns for label, value and optional color."),
            )
            .child(input(&self.chart_grid))
            .child(
                row()
                    .gap_1()
                    .child("Hole %")
                    .child(div().min_w_0().flex_1().child(input(&self.chart_hole))),
            )
            .child("Add chart")
            .child(buttons(None))
            .children(
                self.cue()
                    .layers
                    .iter()
                    .filter(|l| matches!(l.widget.as_deref(), Some(widget::Widget::Chart(_))))
                    .enumerate()
                    .map(|(n, l)| {
                        let i = l.item;
                        let raw = &self.show().data["slides"][&self.cue().id]["items"][i];
                        col()
                            .gap_1()
                            .child(
                                row()
                                    .child(button(
                                        cx,
                                        "",
                                        format!(
                                            "Load #{} ({})",
                                            n + 1,
                                            string(&raw["chart"]["type"])
                                        ),
                                        Cmd::LoadChart(i),
                                    ))
                                    .child(spacer())
                                    .child(button(cx, "delete", "", Cmd::RemoveWidget(i))),
                            )
                            .child(format!("Update chart #{}", n + 1))
                            .child(buttons(Some(i)))
                    }),
            )
    }
    fn edit_panel(&self, main: Div, width: f32, cx: &Context<Self>) -> Div {
        let e = &self.editor;
        let mut preview = e.cue.clone();
        let mut layer = e.style.clone();
        let (body, _) = e.lyric_body(cx);
        if let Some(draft) = &e.table {
            draft.preview(&mut layer, &body);
        } else if layer.text != body || e.styled {
            layer.text = body;
            let mut item = e.inline.clone().unwrap_or_else(|| {
                self.show().data["slides"][&preview.id]["items"][layer.item].clone()
            });
            if item["lines"].is_array() {
                crate::formatting::update(&mut item, &layer, e.styled);
                layer = Layer::read(layer.item, &item);
            } else {
                layer.rich = crate::rich::Rich::plain(&layer);
            }
        }
        let layers = Arc::make_mut(&mut preview.layers);
        if let Some(old) = layers.iter_mut().find(|l| l.item == layer.item) {
            *old = layer;
        } else {
            layers.push(layer);
        }
        e.position.preview(layers);
        self.indicator_preview(&mut preview);
        self.captions_preview(&mut preview);
        let box_buttons = row()
            .id("text-boxes")
            .overflow_x_scroll()
            .flex_none()
            .children(
                e.cue
                    .layers
                    .iter()
                    .filter(|l| l.editable && l.image.is_none())
                    .enumerate()
                    .map(|(n, l)| {
                        button(
                            cx,
                            "",
                            shapes::box_name(
                                &self.show().data["slides"][&e.cue.id]["items"][l.item],
                                n,
                            ),
                            BoxAt(n),
                        )
                        .when(l.item == e.style.item, |v| {
                            v.bg(crate::theme::chrome(LIGHT))
                        })
                    }),
            )
            .children(
                e.cue
                    .layers
                    .iter()
                    .filter(|l| table::is_layer(l))
                    .enumerate()
                    .map(|(n, l)| {
                        button(
                            cx,
                            "",
                            format!("Table {}", n + 1),
                            Table(table::Action::Select(l.item)),
                        )
                        .when(l.item == e.style.item, |d| {
                            d.bg(crate::theme::chrome(LIGHT))
                        })
                    }),
            )
            .child(button(cx, "add", tr("Text"), AddBox))
            .child(button(cx, "add", "Shape", AddShape))
            .child(button(cx, "add", tr("Table"), Table(table::Action::Add)))
            .when(e.table.is_none() && !e.position.active(), |d| {
                d.child(button(cx, "delete", "", RemoveBox))
            });
        main.child(
            col()
                .id("editor")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.layer_shelf.body_scroll)
                .p_4()
                .gap_2()
                .child(
                    row()
                        .gap_2()
                        .child(div().flex_1().child(input(&e.title)))
                        .child(div().w(relative(0.32)).child(input(&e.group))),
                )
                .child(row().justify_center().child(self.position_preview(
                    &preview,
                    (width - 38.).min(480.),
                    cx,
                )))
                .child(
                    row()
                        .gap_2()
                        .child(div().min_w_0().flex_1().child(box_buttons))
                        .child(self.rotation_controls(cx)),
                )
                .when(!e.position.active(), |d| {
                    d.when_else(
                        e.table.is_some(),
                        |d| d.child(self.table_body(cx)),
                        |d| d.child(self.chord_editor(width, cx)),
                    )
                })
                .child(title("Speaker notes"))
                .child(input(&e.notes).h(px(67.))),
        )
        .child(bar().bg(crate::theme::chrome(PANEL)).p_1().when_else(
            e.position.discard_pending,
            |d| {
                d.child(button(cx, "", "Keep editing", Position("keep")))
                    .child(spacer())
                    .child(
                        button(cx, "", "Discard draft?", Position("confirm-discard"))
                            .bg(crate::theme::chrome(RED)),
                    )
            },
            |d| {
                let compact = width < 500.;
                d.child(button(
                    cx,
                    "undo",
                    if compact { tr("") } else { tr("Undo") },
                    Undo(false),
                ))
                .child(button(
                    cx,
                    "duplicate",
                    if compact { tr("") } else { tr("Duplicate") },
                    Duplicate,
                ))
                .when(e.changed(self.show(), cx), |d| {
                    d.child(button(cx, "", "Discard", Position("discard")))
                })
                .child(spacer())
                .child(
                    button(
                        cx,
                        "save",
                        if compact { "Apply" } else { "Apply changes" },
                        Apply,
                    )
                    .bg(crate::theme::chrome(LIGHT)),
                )
            },
        ))
    }
    fn general_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let toggle = |label: &'static str, active: bool, cmd: Cmd| {
            button(
                cx,
                "",
                format!("{}  {}", if active { "✓" } else { "○" }, tr(label)),
                cmd,
            )
            .justify_start()
            .when(active, |b| b.bg(crate::theme::chrome(0x922561)))
        };
        let lang = locale::choices()
            .iter()
            .find(|(code, _)| locale::selected(code))
            .map(|(_, name)| name.as_str())
            .unwrap_or("English");
        main.child(col().id("general-settings").size_full().overflow_y_scroll().p_4().gap_3()
            .child(row().gap_2().flex_none().child(title("General")).child(spacer())
                .child(button(cx,"back",tr("Settings"),Page("Settings"))))
            .child(row().flex_wrap().gap_2().flex_none().child(button(cx,"",format!("{}  ·  {}",tr("Language"),lang),Page("Language")))
                .child(self.welcome_settings(cx)))
            .child(toggle("Hide button labels",self.prefs.labels_disabled,ToggleLabels))
            .child(toggle("Full group colors",self.prefs.full_colors, FullColors))
            .child(title("Slide"))
            .child(row().flex_wrap().flex_none().gap_2()
                .child(button(cx,"groups","Manage groups",Page("Groups")))
                .child(button(cx,"settings","Keyboard shortcuts",Page("Shortcuts"))))
            .child(self.navigation_switches(cx))
            .child(div().text_color(crate::theme::chrome(MUTED)).child(
                "In Show mode, type a slide number and pause, or use the first letter of a slide. Assigned letters take priority. Next project item allows navigation across show boundaries.")))
    }
    fn settings_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let list = col()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .gap_2()
            .p_3()
            .child(
                row()
                    .gap_2()
                    .flex_none()
                    .child(button(cx, "settings", "Keyboard shortcuts", Page("Shortcuts")).flex_1())
                    .child(button(cx, "settings", "General", Page("General")).flex_1()),
            )
            .child(button(cx, "audio", "Audio outputs", Page("Routing")))
            .child(button(
                cx,
                "timer",
                "Performance monitor",
                Page("Performance"),
            ))
            .when(cfg!(all(windows, target_arch = "x86_64")), |s| {
                s.child(button(cx, "video", "Record audience video", Page("Record")))
                    .child(button(cx, "play", "NDI® video output", Page("Broadcast")))
                    .child(broadcast::credit(cx))
            })
            .child(button(cx, "settings", "FreeShow API", Page("API")))
            .child(button(cx, "folder", "S3 backups", Page("S3")))
            .child(button(cx, "settings", "MIDI and OSC", Page("Controls")))
            .when(cfg!(windows), |s| {
                s.child(button(cx, "audio", "Spotify desktop", Page("Spotify")))
            })
            .child(button(cx, "text", "Text and RSS feeds", Page("Feeds")))
            .child(button(cx, "text", "Interactions", Page("Interaction")))
            .child(button(cx, "calendar", "Song usage", Page("Usage")))
            .child(button(
                cx,
                "calendar",
                "Planning Center Services",
                Page("Services"),
            ))
            .child(self.profile_settings(cx))
            .child(button(cx, "paint", "Themes", Page("Themes")))
            .child(button(cx, "text", tr("Language"), Page("Language")))
            .child(title("Output displays"))
            .child(self.display_settings(cx))
            .child(title("Project"))
            .child(button(cx, "folder", tr("Open project"), Open("Project")))
            .child(button(cx, "save", "Save project as…", Save(true)))
            .child(button(cx, "back", "Return to show", Page("Show")));
        main.child(list)
    }
    fn help_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        main.child(col().size_full().id("help-scroll").overflow_y_scroll().p_6().gap_3().child(title("FreeShow GPUI  •  0.1  •  Preview")).child(self.guide_button(cx)).child("Click a slide to send it live. Shift-click to edit without presenting.").child("Ctrl-click to select slides. Ctrl+Shift-click selects a range. Escape ends selection.").child(self.shortcut_help(cx)).child("Changes are saved locally after Apply. Export a .show copy or save the whole project as a .fsproject file.").child("Based on ChurchApps FreeShow  •  GPLv3").when(cfg!(all(windows,target_arch="x86_64")),|s|s.child(broadcast::credit(cx))).child(button(cx,"back","Back",Page("Show"))))
    }
    pub(super) fn transport(
        &self,
        video: bool,
        s: freeshow_media::Status,
        cx: &Context<Self>,
    ) -> Div {
        use freeshow_media::Control as C;
        let control = |caption: &'static str, action: C| {
            button(cx, "", caption, Playback(video, action)).px_1()
        };
        let clock = |ms: u64| format!("{}:{:02}", ms / 60000, ms / 1000 % 60);
        let resume = s.paused || s.ended;
        row()
            .gap_1()
            .child(control(
                if resume { "Play" } else { "Pause" },
                C::Pause(!resume),
            ))
            .child(control("−5s", C::Seek(s.position_ms.saturating_sub(5000))))
            .child(format!(
                "{} / {}",
                clock(s.position_ms),
                clock(s.duration_ms)
            ))
            .child(control(
                "+5s",
                C::Seek((s.position_ms + 5000).min(s.duration_ms)),
            ))
            .child(control(
                if s.muted { "Unmute" } else { "Mute" },
                C::Mute(!s.muted),
            ))
            .child(control("−", C::Volume(s.volume.saturating_sub(10))))
            .child(format!("{}%", s.volume))
            .child(control("+", C::Volume((s.volume + 10).min(100))))
            .child(control("Loop", C::Repeat(!s.repeat)).when(s.repeat, |b| {
                b.bg(crate::theme::chrome(DARK))
                    .text_color(crate::theme::chrome(PINK))
            }))
    }
    fn tray(&self, width: f32, tray_height: f32, cx: &Context<Self>) -> Div {
        let p = self.project();
        let drawer = self.welcome.guide_drawer(self.drawer);
        let mut body = col()
            .id("drawer-body")
            .overflow_y_scroll()
            .flex_1()
            .p_2()
            .gap_2();
        let mut bar = self
            .welcome
            .guide_track(bar(), welcome::Track::Tabs)
            .id("tray-tabs")
            .overflow_x_scroll()
            .justify_start()
            .px_2()
            .gap_1()
            .h(px(40.))
            .font_weight(FontWeight::BOLD);
        for (i, t) in [
            ("shows", "Shows"),
            ("media", "Media"),
            ("overlays", "Overlays"),
            ("audio", "Audio"),
            ("scripture", "Scripture"),
            ("video", "Player"),
            ("display", "Live"),
            ("timer", "Timers"),
            ("text", "Variables"),
            ("templates", "Templates"),
            ("paint", "Effects"),
            ("functions", "Functions"),
        ] {
            bar = bar.child(
                button(
                    cx,
                    i,
                    if self.prefs.labels_disabled {
                        SharedString::default()
                    } else {
                        tr(t)
                    },
                    Drawer(t),
                )
                .when(self.prefs.labels_disabled, |b| {
                    b.tooltip(move |w, cx| Tooltip::new(tr(t)).build(w, cx))
                })
                .px(px(if self.prefs.labels_disabled {
                    12.
                } else if width < 1310. {
                    3.
                } else {
                    6.
                }))
                .h_full()
                .when(t == drawer, |v| v.bg(crate::theme::chrome(LIGHT))),
            );
        }
        bar = bar.child(spacer());
        if width >= 1080. {
            bar = bar.child(
                div()
                    .flex_none()
                    .w(px((width * 0.193).clamp(162., 310.)
                        - if drawer.is_empty() { 0. } else { 36. }))
                    .child(input(if drawer == "Shows" {
                        self.pool.query().unwrap_or(&self.finder.query)
                    } else {
                        &self.finder.query
                    })),
            );
        } else if drawer != "Shows" {
            bar = bar.child(button(cx, "search", "", Search));
        }
        if !drawer.is_empty() {
            bar = bar.child(button(cx, "close", "", Drawer(drawer)));
        }
        let mut controls = row()
            .flex_none()
            .gap_2()
            .bg(crate::theme::chrome(LIGHT))
            .px_2()
            .h(px(42.));
        controls = self.welcome.guide_track(controls, welcome::Track::Tools);
        match drawer {
            "Metronome" => {
                (controls, body) = self.metronome_controls(controls, body, cx);
            }
            "Effects" => {
                let (head, content) = self.effects_tray(cx);
                controls = controls.child(head);
                body = body.child(content);
            }
            "Player" => {
                let (head, content) = self.slide_video_tray(cx);
                controls = controls.child(head);
                body = body.child(content);
            }
            "Live" => {
                let (head, content) = self.live_tray(cx);
                controls = controls
                    .child(button(cx, "", "Microphone", Page("Microphone")))
                    .child(button(cx, "text", "Captions", Page("Captions")))
                    .child(button(cx, "", "Icecast", Page("Icecast")))
                    .when(cfg!(windows), |d| {
                        d.child(button(cx, "", "RTMP / WebRTC", Page("RTMP")))
                    })
                    .child(head);
                body = body.child(content);
            }
            "Variables" => {
                let (head, content) = self.variable_tray(cx);
                controls = controls.child(head);
                body = body.child(content);
            }
            "Timers" => {
                let (head, content) = self.timer_tray(cx);
                controls = controls.child(head);
                body = body.child(content);
            }
            "Scripture" => {
                let (head, content) = self.scripture_tray(cx);
                controls = controls.child(head);
                body = body.child(content);
            }
            "Shows" => {
                if self.show_tags_open() {
                    return self.show_tags_panel(tray_height, bar, controls, cx);
                }
                if self.pool.active() {
                    return self.pool_panel(width, tray_height, bar, controls, cx);
                }
                controls = self
                    .pool_controls(controls, cx)
                    .child(button(cx, "folder", "Library", Page("Library")))
                    .child(button(cx, "", "Organize", Page("Organize")))
                    .child(
                        button(
                            cx,
                            "",
                            "★",
                            Organize(organization::Action::Filter(
                                if self.organization.filter == organization::Filter::Favorites {
                                    organization::Filter::All
                                } else {
                                    organization::Filter::Favorites
                                },
                            )),
                        )
                        .when(
                            self.organization.filter == organization::Filter::Favorites,
                            |v| v.text_color(crate::theme::chrome(PINK)),
                        ),
                    )
                    .when(
                        self.organization.filter != organization::Filter::All
                            && self.organization.filter != organization::Filter::Favorites,
                        |v| {
                            v.child(
                                div()
                                    .max_w(px(116.))
                                    .truncate()
                                    .text_color(crate::theme::chrome(PINK))
                                    .child(self.organization.filter.label(p).to_owned()),
                            )
                        },
                    )
                    .child(button(cx, "import", "Import shows", Open(drawer)))
                    .child(button(cx, "add", tr("New show"), New))
                    .when(width < 1080., |b| {
                        b.child(div().w(px(175.)).child(input(&self.finder.query)))
                    });
                controls = self.show_tags_button(controls, cx);
                let total = if self.finder.active {
                    self.finder.results.len()
                } else {
                    p.shows.len()
                };
                controls = controls.child(if self.finder.pending {
                    "Searching…".into()
                } else if total == 0 {
                    "No matching shows".into()
                } else if total == 1 {
                    "1 result".into()
                } else {
                    format!("{} results", total)
                });
                if self.finder.active {
                    controls = controls.child(button(cx, "close", tr("Clear search"), ResetSearch));
                }
                let hits = uniform_list(
                    "show-results",
                    total,
                    cx.processor(|d, range: std::ops::Range<usize>, _, cx| {
                        range
                            .filter_map(|r| {
                                let (i, n) = if d.finder.active {
                                    *d.finder.results.get(r)?
                                } else {
                                    (r, 0)
                                };
                                let s = d.project().shows.get(i)?;
                                let c = s.cues.get(n)?;
                                Some(
                                    button(
                                        cx,
                                        "show",
                                        if organization::favorite(s) {
                                            format!("★  {}", s.name())
                                        } else {
                                            s.name().to_owned()
                                        },
                                        Locate(i, n),
                                    )
                                    .bg(crate::theme::chrome(DARK))
                                    .justify_start()
                                    .w_full()
                                    .children(d.show_tag_badges(s))
                                    .child(div().text_color(rgb(c.accent)).child(format!(
                                        "{}   {}",
                                        n + 1,
                                        c.group
                                    )))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(crate::theme::chrome(MUTED))
                                            .child(
                                                c.text
                                                    .lines()
                                                    .next()
                                                    .unwrap_or("")
                                                    .chars()
                                                    .take(160)
                                                    .collect::<String>(),
                                            ),
                                    ),
                                )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1();
                return col()
                    .flex_none()
                    .h(px(tray_height))
                    .bg(crate::theme::chrome(PANEL))
                    .child(bar)
                    .child(controls.id("org-drawer-controls").overflow_x_scroll())
                    .child(hits);
            }
            "Media" | "Audio" => return self.media_drawer(width, tray_height, bar, controls, cx),
            "Overlays" => {
                let (head, content) = self.overlay_tray(cx);
                controls = controls.child(head);
                body = body.child(content);
            }
            "Templates" => {
                let (head, content) = self.template_tray(cx);
                controls = controls.child(head);
                body = body.child(content);
            }
            "Calendar" => {
                controls = controls
                    .child(tr("Project"))
                    .child(div().w(px(220.)).child(input(&self.project_title)))
                    .child(tr("Date"))
                    .child(div().w(px(160.)).child(input(&self.date)))
                    .child(button(cx, "save", "Save event", Planning));
                body = body.child(
                    row()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(input(&self.agenda).h(px(75.))),
                        )
                        .child(
                            col()
                                .w(px(355.))
                                .gap_1()
                                .child(input(&self.order.name))
                                .child(
                                    row()
                                        .gap_1()
                                        .child(button(
                                            cx,
                                            "save",
                                            "Section before show",
                                            Section(false),
                                        ))
                                        .when(p.section(self.selection.show).is_some(), |b| {
                                            b.child(button(
                                                cx,
                                                "delete",
                                                tr("Remove"),
                                                Section(true),
                                            ))
                                        }),
                                ),
                        ),
                );
            }
            "Functions" => {
                body = body.child(self.macro_buttons(cx));
                controls = controls
                    .child(button(cx, "display", "OBS", Page("OBS")))
                    .child(button(cx, "layout", "Scenes", Page("Scenes")))
                    .child(button(cx, "display", tr("Camera"), Page("Camera")))
                    .child(button(cx, "timer", tr("Timeline"), Page("Timeline")))
                    .child(icon("timer", 20., PINK))
                    .child(tr("Countdown"))
                    .child(div().w(px(70.)).child(input(&self.minutes)))
                    .child(tr("minutes"))
                    .child(button(cx, "play", tr("Start"), StartTimer))
                    .child(button(cx, "stop", tr("Stop"), Clear("Timer")));
                body = body.child(
                    row()
                        .child(button(
                            cx,
                            "display",
                            if self.remote.is_some() {
                                "Stop LAN remote"
                            } else {
                                "Start LAN remote"
                            },
                            ToggleRemote,
                        ))
                        .child(button(cx, "display", "Connect to host", OpenController))
                        .child(button(cx, "stage", "Stage window", ToggleOutput(true)))
                        .child(button(cx, "draw", tr("Draw"), Page("Draw")))
                        .child(button(cx, "refresh", "Loop slides", Loop))
                        .child(button(cx, "settings", tr("Settings"), Page("Settings"))),
                );
                body = if let Some(r) = &self.remote {
                    body.child(
                        row()
                            .child(
                                button(cx, "", "Copy address", CopyRemote)
                                    .bg(crate::theme::chrome(LIGHT)),
                            )
                            .child(button(
                                cx,
                                "",
                                if r.sharing() {
                                    "Stop sharing list"
                                } else {
                                    "Share slide titles and text excerpts"
                                },
                                ToggleRemoteList,
                            ))
                            .child(div().flex_1().truncate().child(r.url.clone())),
                    )
                } else {
                    body.child("Use the remote only on a trusted private network. Anyone with its link can view and control slides over HTTP.")
                };
            }
            _ => {}
        }
        col()
            .flex_none()
            .bg(crate::theme::chrome(PANEL))
            .child(bar)
            .when(!drawer.is_empty(), |x| {
                x.h(px(tray_height))
                    .child(controls.id("tray-controls").overflow_x_scroll())
                    .child(body)
            })
    }
}
impl Render for Desk {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ui_build = crate::performance::frames::operator();
        if std::mem::take(&mut self.probe_frame) {
            frame_milestone("building first frame");
            w.on_next_frame(|w, _| {
                frame_milestone("next frame");
                w.set_window_title("FreeShow GPUI - Frame ready");
            });
            w.request_animation_frame();
        }
        self.presented.update(self.screen.program_frame(), w);
        self.live.retire(w);
        self.preview.retire(w);
        self.slide_videos.presented.update(&self.screen, w);
        self.screen.animate(w);
        self.animate_effect_preview(w);
        let view = w.viewport_size();
        let width = f32::from(view.width);
        let side = (width * 0.193).clamp(200., 310.).floor();
        let [left, right, tray] = self.prefs.panes.layout(width, view.height.into());
        let collapsed = self.panels_hidden.is_some()
            && self.page == "Show"
            && self.drawer.is_empty()
            && !self.welcome.active();
        let (left, right) = if collapsed { (0., 0.) } else { (left, right) };
        let height = f32::from(view.height)
            - if self.welcome.guide_drawer(self.drawer).is_empty() {
                120.
            } else {
                80. + tray
            };
        let menu = self.welcome.guide_menu(self.menu);
        let mut head = row()
            .h(px(26.))
            .flex_none()
            .text_size(px(12.))
            .bg(crate::theme::chrome(DARK));
        for t in ["File", "Edit", "View", "Help"] {
            head = head.child(
                button(
                    cx,
                    "",
                    tr(t),
                    if t == "Help" { Page("Help") } else { Menu(t) },
                )
                .h_full()
                .when(menu == t, |b| b.bg(crate::theme::chrome(LIGHT))),
            );
        }
        head = self.stream_badge(head, cx);
        head = self.recording_badge(head, cx);
        head = self.stage_chat_badge(head, cx);
        head = self.microphone_badge(head, cx);
        head = self.icecast_badge(head, cx);
        head = self.rtmp_badge(head, cx);
        head = self.metronome_badge(head, cx);
        head = self.caption_badge(head, cx);
        head = self.camera_alert(head, cx);
        head = self.obs_badge(head, cx);
        head = self.macro_badge(head, cx);
        head = self.broadcast_badge(head, cx);
        head = self.api_badge(head, cx);
        head = self.usage_badge(head, cx);
        head = self.profile_badge(head, cx);
        if !self.status.is_empty() {
            head = head.child(
                button(cx, "", self.status.clone(), Dismiss)
                    .h_full()
                    .min_w_0()
                    .flex_1()
                    .text_color(crate::theme::chrome(0xffdc96)),
            );
        }
        let mut root = col()
            .relative()
            .font_family(self.themes.family())
            .size_full()
            .track_focus(&self.focus)
            .text_size(px(theme::size(if width < 1100. { 12. } else { 13. })))
            .line_height(px(theme::size(18.)))
            .text_color(crate::theme::chrome(TEXT))
            .bg(crate::theme::chrome(PANEL))
            .capture_key_down(cx.listener(Self::context_key))
            .capture_key_down(cx.listener(Self::project_key))
            .capture_key_down(cx.listener(Self::inline_key))
            .on_key_down(cx.listener(Self::shortcut_key))
            .on_drop(cx.listener(|s, paths: &ExternalPaths, w, cx| {
                if !s.welcome.active() {
                    s.import(paths.paths().to_vec(), "Shows", w, cx)
                }
            }))
            .child(head)
            .child(if self.focus_active() {
                self.focus_header(width, cx)
            } else {
                self.top(side, width, cx)
            })
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .relative()
                    .when(!collapsed, |d| d.child(self.left(left, cx)))
                    .child(div().flex_1().h_full().min_w_0().child(self.center(
                        width - left - right,
                        height,
                        cx,
                    )))
                    .when(!collapsed, |d| {
                        d.child(self.right(right, cx))
                            .child(self.pane_grip(panes::Edge::Left, left, cx))
                            .child(self.pane_grip(panes::Edge::Right, right, cx))
                    }),
            )
            .child(self.tray(width, tray, cx))
            .when(!self.welcome.guide_drawer(self.drawer).is_empty(), |root| {
                root.child(self.pane_grip(panes::Edge::Tray, tray, cx))
            });
        root = self.track_panes(root, cx);
        root = self.track_canvas(root, cx);
        if !menu.is_empty() {
            let (x, items) = match menu {
                "File" => (
                    0.,
                    vec![
                        ("New project", NewProject),
                        ("New show", New),
                        ("New show from text…", Quick(quickedit::Action::Open(true))),
                        ("Import shows…", Open("Shows")),
                        ("Show library…", Page("Library")),
                        ("Organize shows and projects…", Page("Organize")),
                        ("Import shows folder…", Open("Folder")),
                        ("Export show…", Save(false)),
                        ("Export song text  ›", Menu("Song text")),
                        ("Export OpenLyrics…", ExportLyrics),
                        ("Export SongBeamer…", ExportSongBeamer),
                        ("Export PowerPoint…", ExportPowerPoint),
                        ("Open project…", Open("Project")),
                        ("Previous projects", Archive),
                        ("Save project as…", Save(true)),
                        ("Export FreeShow project…", ExportProject),
                        ("Export project with media…", ExportPacked),
                        ("Show text handout (PDF)…", Handout(false)),
                        ("Project text handout (PDF)…", Handout(true)),
                        ("Export slide image…", Page("Slide image")),
                        ("Import from clipboard", ImportClipboard),
                        ("Quit", Quit),
                    ],
                ),
                "Song text" => (
                    0.,
                    vec![
                        ("‹  File", Menu("File")),
                        (
                            "Plain lyrics (.txt)…",
                            ExportSong(song_export::Format::Lyrics),
                        ),
                        (
                            "Text with chords (.txt)…",
                            ExportSong(song_export::Format::Text),
                        ),
                        (
                            "ChordPro (.cho)…",
                            ExportSong(song_export::Format::ChordPro),
                        ),
                        (
                            "OpenSong (.xml)…",
                            ExportSong(song_export::Format::OpenSong),
                        ),
                    ],
                ),
                "Edit" if self.marks.active() => (42., self.selection_menu()),
                "Edit" => (
                    42.,
                    vec![
                        ("Undo", Undo(false)),
                        ("Redo", Undo(true)),
                        ("Edit slide", Page("Edit")),
                        ("Select all slides", Bulk(multiselect::Action::All)),
                        ("Find and replace…", Page("Replace")),
                        ("Quick edit…", Quick(quickedit::Action::Open(false))),
                        ("Add slide", Add),
                        ("Copy slide", CopySlide),
                        ("Cut slide", CutSlide),
                        ("Paste slide", PasteSlide),
                        ("Duplicate slide", Duplicate),
                        (
                            if self.cue().disabled {
                                "Enable in layout"
                            } else {
                                "Disable in layout"
                            },
                            ToggleDisabled,
                        ),
                        (
                            if self.show().options(self.cue())["end"] == true {
                                "Remove end marker"
                            } else {
                                "Loop to start after slide"
                            },
                            ToggleEnd,
                        ),
                        ("Remove from layout", Delete),
                        ("Cut slide in half", SplitSlide),
                    ],
                ),
                _ => (
                    85.,
                    vec![
                        ("Output", ToggleOutput(false)),
                        ("Stage", ToggleOutput(true)),
                        ("Full screen", Fullscreen),
                        ("Grid", ViewMode(views::Mode::Grid)),
                        ("Simple", ViewMode(views::Mode::Simple)),
                        ("Groups", ViewMode(views::Mode::Groups)),
                        ("Grouped", ViewMode(views::Mode::Grouped)),
                        ("List", ViewMode(views::Mode::List)),
                        ("Lyrics", ViewMode(views::Mode::Lyrics)),
                        ("Text", ViewMode(views::Mode::Text)),
                        (
                            if collapsed {
                                "Show panels"
                            } else {
                                "Hide panels"
                            },
                            TogglePanels,
                        ),
                        ("Focus mode", FocusMode),
                        ("Mute main audio", MuteMain),
                        ("Settings", Page("Settings")),
                        ("Interactions", Page("Interaction")),
                        (
                            if self.prefs.full_colors {
                                "Underline group colors"
                            } else {
                                "Full group colors"
                            },
                            FullColors,
                        ),
                    ],
                ),
            };
            root = root
                .child(div().absolute().inset_0().occlude().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, w, cx| s.handle(Dismiss, w, cx)),
                ))
                .child(
                    col()
                        .absolute()
                        .top(px(26.))
                        .left(px(x))
                        .w(px(250.))
                        .id(menu)
                        .max_h(px((f32::from(view.height) - 34.).max(50.)))
                        .overflow_y_scroll()
                        .bg(crate::theme::chrome(LIGHT))
                        .shadow_lg()
                        .occlude()
                        .children(items.into_iter().map(|(t, c)| {
                            button(cx, "", tr(t), c).justify_start().flex_shrink_0()
                        })),
                );
        }
        let root = self.render_context(root, width, view.height.into(), cx);
        self.welcome_view(root, width, view.height.into(), cx)
    }
}
