use super::{Action, Draft, layout::*};
use crate::{Cmd, Desk, col, row};
use gpui::{prelude::*, *};
use gpui_component::input::Input;
use std::{cell::Cell, rc::Rc};

const ACCENT: u32 = 0xbc1667;
const MUTED: u32 = 0xa2acbe;
const COLORS: [u32; 9] = [
    0xffffff, 0xbbbfd2, 0xffcd62, 0x70e6a0, 0x6abfff, 0xf35cad, 0xff4c5d, 0x19223a, 0x050509,
];
fn button(cx: &Context<Desk>, label: impl Into<String>, a: Action) -> Stateful<Div> {
    let key = SharedString::from(format!("stage-{a:?}"));
    row()
        .id(key)
        .flex_none()
        .h(px(28.))
        .px_2()
        .bg(rgb(0x34364a))
        .cursor_pointer()
        .hover(|d| d.bg(rgb(0x515468)))
        .active(|d| d.bg(rgb(ACCENT)))
        .child(div().truncate().max_w(px(160.)).child(label.into()))
        .on_click(cx.listener(move |d, _, w, cx| d.handle(Cmd::Stage(a.clone()), w, cx)))
}
fn band() -> Div {
    row().w_full().gap_1().flex_wrap().flex_none()
}
fn hint(text: impl Into<String>) -> Div {
    div().text_color(rgb(MUTED)).child(text.into())
}
fn palette(cx: &Context<Desk>, foreground: bool, chosen: u32) -> Div {
    row()
        .flex_wrap()
        .gap_1()
        .child(hint(if foreground { "Text" } else { "Background" }))
        .children(COLORS.map(|c| {
            let action = if foreground {
                Action::Color(c)
            } else {
                Action::Background(c)
            };
            button(cx, "", action)
                .size(px(19.))
                .bg(rgb(c))
                .when(chosen == c, |s| s.border_2().border_color(rgb(0xee167c)))
        }))
}
fn point_in_layout(p: Point<Pixels>, b: Bounds<Pixels>) -> [f32; 2] {
    let factor = 1920. / f32::from(b.size.width).max(1.);
    [
        f32::from(p.x - b.origin.x) * factor,
        f32::from(p.y - b.origin.y) * factor,
    ]
}
impl Desk {
    pub(crate) fn stage_chat_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        let super::link::Panel::Live {
            session, unread, ..
        } = &self.designer.link
        else {
            return head;
        };
        let label = if session.mirror.mode == super::link::mirror::Mode::Active {
            if session.mirror.host {
                "Sharing stage".into()
            } else {
                "Viewing stage".into()
            }
        } else if *unread > 0 {
            format!("Stage • {unread} new")
        } else if session.connected.is_some() {
            "Stage linked".into()
        } else if session.invite.is_some() {
            "Stage host".into()
        } else {
            "Stage joining".into()
        };
        head.child(
            crate::ui::button(cx, "", label, Cmd::Page("Stage"))
                .bg(rgb(0x23615a))
                .h_full(),
        )
        .child(
            crate::ui::button(cx, "stop", "Stop", Cmd::Stage(Action::StopLink))
                .bg(rgb(0x842b46))
                .h_full(),
        )
    }

    fn peer_layout_controls(&self, cx: &Context<Self>) -> Div {
        use super::{Action::Peer, PeerControl::*};
        let Some(access) = self.peer_access() else {
            return div();
        };
        let book = &self.designer.book;
        let current = access
            .selected
            .as_ref()
            .filter(|key| access.permits(book, key))
            .and_then(|key| book.pinned(key))
            .or_else(|| book.layouts.get(book.active?));
        let title = current.map_or("", |l| l.name.as_str());
        let mut panel = col().flex_none().gap_1().child(
            band()
                .child(button(
                    cx,
                    if access.open {
                        "Close controls"
                    } else {
                        "API peer layouts…"
                    },
                    Peer(Menu),
                ))
                .child(hint(format!("Guest sees {title}")))
                .when(access.selected.is_some(), |d| {
                    d.child(button(cx, "Return to original", Peer(Original)))
                }),
        );
        if !access.open {
            return panel;
        }
        if let Some(key) = &access.review {
            if let Some(layout) = book.pinned(key)
                && let Ok(preview) = self.layout_preview(key)
            {
                panel=panel.child(hint(format!("Allow API clients to switch this guest to “{}”? The guest can see the visible text, private notes and live fields on future cues.",layout.name)))
                    .child(preview.draw(&self.screen,320.,&self.fonts))
                    .child(band().child(button(cx,"Allow with notes",Peer(Approve(key.clone()))).bg(rgb(0x23615a)))
                        .child(button(cx,"Cancel review",Peer(Cancel))));
            } else {
                panel = panel.child(band().child(hint("Preview unavailable")).child(button(
                    cx,
                    "Cancel review",
                    Peer(Cancel),
                )));
            }
            return panel;
        }
        let mut choices = band();
        for (key, layout) in book.keys.iter().zip(&book.layouts) {
            if !layout.items.iter().any(super::link::mirror::supported) {
                continue;
            }
            let approved = access.permits(book, key);
            let label = if approved {
                format!("Revoke • {}", layout.name)
            } else {
                format!("Review • {}", layout.name)
            };
            let action = if approved {
                Revoke(key.clone())
            } else {
                Review(key.clone())
            };
            choices = choices
                .child(button(cx, label, Peer(action)).when(approved, |b| b.bg(rgb(0x842b46))));
        }
        panel.child(hint("Review each layout before allowing switches on this link. Local windows keep their settings."))
            .child(choices.child(button(cx,"Revoke all",Peer(Reset))))
    }
    fn stage_link_controls(&self, cx: &Context<Self>) -> Div {
        use super::{Action::*, link::Panel};
        let stack = col().flex_none().gap_1();
        match &self.designer.link {
            Panel::Off => stack.child(
                band()
                    .child(button(cx, "Stage link…", SetupLink))
                    .child(hint("Send to stage stays local. Only this layout shows the last three messages.")),
            ),
            Panel::Setup { interface, invite } => {
                let notice = "Link two computers on a trusted private LAN. Messages from the linked peer appear immediately on this stage layout. Lock or Clear all stops the link.";
                stack
                    .child(hint(notice))
                    .child(
                        band()
                            .child(button(cx, "Host on LAN", HostLink))
                            .child(Input::new(interface).w(px(180.)))
                            .child(button(cx, "Cancel", StopLink)),
                    )
                    .child(
                        band()
                            .child(div().flex().flex_1().min_w(px(180.)).child(Input::new(invite).w_full()))
                            .child(button(cx, "Check invitation", ReviewLink)),
                    )
            }
            Panel::Check(invite) => {
                let notice = format!(
                    "Join {}? Verify the host before connecting. Both stages will show linked messages. No slides or previous notes are sent.",
                    invite.address,
                );
                stack.child(hint(notice)).child(
                    band().child(button(cx, "Connect", JoinLink)).child(button(cx, "Cancel", StopLink)),
                )
            }
            Panel::Live { session, composer, .. } => {
                if let Some(ip) = session.connected {
                    let status = format!("Linked to {ip} • encrypted • both stages see these messages");
                    let paired = stack
                        .child(band().child(hint(status)).child(button(cx, "Stop link", StopLink)))
                        .child(
                            band()
                                .child(div().flex().flex_1().min_w(px(142.)).child(Input::new(composer).w_full()))
                                .child(button(cx, "Send to peer", SendLink).bg(rgb(0x23615a))),
                        );
                    use super::link::mirror::{Choice, Mode};
                    let choose = |label: &'static str, choice| button(cx, label, ShareStage(choice));
                    match (session.mirror.host, session.mirror.mode) {
                        (true, Mode::Chat) if self.designer.can_share_stage() =>
                            paired.child(band().child(choose("Share layout…", Choice::Review))
                                .child(hint("Only chat is shared."))),
                        (_, Mode::Chat) => paired,
                        (_, Mode::Review) => paired
                            .child(hint("Offer visible text, formatted slide previews, private notes and live fields to this peer? Future cues are shared until stopped. Media and local chat stay private."))
                            .child(band().child(choose("Offer with notes", Choice::Offer))
                                .child(choose("Cancel", Choice::Stop))),
                        (true, Mode::Offered) => paired.child(band()
                            .child(hint("Waiting for the peer to accept. No stage content sent."))
                            .child(choose("Cancel offer", Choice::Stop))),
                        (false, Mode::Offered) => paired
                            .child(hint("Follow the host’s approved layouts, text and private notes on your preview and primary stage window? Your audience and other stages stay local."))
                            .child(band().child(choose("View stage", Choice::Follow))
                                .child(choose("Decline", Choice::Stop))),
                        (host, Mode::Active) => paired.child(band()
                            .child(choose(if host { "Stop sharing" } else { "Stop viewing" }, Choice::Stop).bg(rgb(0x842b46)))
                            .child(hint(if host { "Sharing stage text and notes" } else { "Following host on primary stage only" })))
                            .when(host && self.api_running(),|p|p.child(self.peer_layout_controls(cx))),
                    }
                } else if let Some(invite) = &session.invite {
                    let notice = "One use. Anyone with this invitation can join and post to your stage. Share it privately and clear the clipboard.";
                    stack
                        .child(
                            band()
                                .child(hint(format!("Waiting on {} • 5 min limit", invite.address)))
                                .child(button(cx, "Copy invitation", CopyLink))
                                .child(button(cx, "Stop link", StopLink)),
                        )
                        .child(hint(notice))
                } else {
                    stack.child(band().child(hint("Connecting to stage…")).child(button(cx, "Cancel", StopLink)))
                }
            }
        }
    }
    pub fn stage_panel(&self, main: Div, width: f32, height: f32, cx: &Context<Self>) -> Div {
        use super::Action::*;
        let d = &self.designer;
        let width = (width - 32.).max(100.);
        let mut body = col()
            .id("stage-scroll")
            .size_full()
            .overflow_y_scroll()
            .p_2()
            .gap_2();
        if let Some(message) = &d.error {
            body = body.child(div().text_color(rgb(0xffcd62)).child(message.clone()));
        }
        let open = row()
            .id("stage-window")
            .h(px(28.))
            .px_2()
            .cursor_pointer()
            .bg(rgb(ACCENT))
            .child(if self.outputs[1].is_some() {
                "Close stage window"
            } else {
                "Open stage window"
            })
            .on_click(cx.listener(|d, _, w, cx| d.handle(Cmd::ToggleOutput(true), w, cx)));
        if let Some(draft) = &d.draft {
            let w = width.min((height - 276.).max(164.) * 16. / 9.);
            let top = band()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(125.))
                        .child(Input::new(&draft.name).w_full()),
                )
                .child(button(cx, "Undo", Undo).when(draft.undo.is_empty(), |b| b.opacity(0.5)))
                .child(button(cx, "Redo", Redo).when(draft.redo.is_empty(), |b| b.opacity(0.5)))
                .child(button(cx, "Export", Export))
                .child(button(cx, "Cancel", Cancel))
                .child(button(cx, "Save & use", Save).bg(rgb(ACCENT)));
            body = body
                .child(top)
                .child(
                    row()
                        .flex_none()
                        .justify_center()
                        .child(self.stage_canvas(draft, w, cx)),
                )
                .child(
                    band()
                        .child(hint("Drag to move. Drag the lower right corner to resize."))
                        .child(
                            button(cx, if draft.grid { "Snap 20 px" } else { "Snap off" }, Grid)
                                .when(draft.grid, |b| b.bg(rgb(ACCENT))),
                        ),
                )
                .child(self.stage_tools(draft, cx));
        } else {
            let mut layouts = band().child(
                button(cx, "Default", Builtin).when(d.book.active.is_none(), |b| b.bg(rgb(ACCENT))),
            );
            for (i, l) in d.book.layouts.iter().enumerate() {
                layouts = layouts.child(
                    button(cx, l.name.clone(), Use(i))
                        .when(d.book.active == Some(i), |b| b.bg(rgb(ACCENT))),
                );
            }
            let w = width.min((height - 145.).max(120.) * 16. / 9.);
            let preview = match self.stage_snapshot() {
                Some(v) => v.draw(&self.screen, w, &self.fonts),
                None => self.screen.stage(w, &self.fonts),
            };
            let mut tools = band()
                .child(open)
                .child(button(cx, "Edit", Edit))
                .child(button(cx, "Duplicate", Duplicate))
                .child(button(cx, "Import", Import))
                .child(button(cx, "Export", Export));
            if d.book.active.is_some() {
                tools = if d.confirm {
                    tools
                        .child(button(cx, "Cancel", Cancel))
                        .child(button(cx, "Confirm delete", Confirm).bg(rgb(0x91263f)))
                } else {
                    tools.child(button(cx, "Delete", Delete))
                };
            }
            body = body
                .child(layouts)
                .when(d.accepts_chat(), |b| {
                    b.child(
                        band()
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w(px(142.))
                                    .child(Input::new(&d.chat_draft).w_full()),
                            )
                            .child(button(cx, "Send to stage", SendChat).bg(rgb(ACCENT)))
                            .child(button(cx, "Clear chat", ClearChat)),
                    )
                    .when(!self.locked, |b| b.child(self.stage_link_controls(cx)))
                })
                .child(row().justify_center().flex_none().child(preview))
                .child(tools)
                .child(self.additional_stages(cx))
                .child(
                    band()
                        .child(hint("New layout"))
                        .child(button(cx, "+ Confidence", New(false)))
                        .child(button(cx, "+ Side by side", New(true))),
                );
        }
        main.child(body)
    }
    fn stage_canvas(&self, draft: &Draft, w: f32, cx: &Context<Self>) -> impl IntoElement {
        let scale = w / 1920.;
        let data = draft.snapshot(cx);
        let scene = self.stage_for(data.clone(), self.designer.edit_cache.clone());
        let mut area = scene
            .draw(&self.screen, w, &self.fonts)
            .id("stage-canvas")
            .cursor_crosshair();
        for (i, item) in data
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.visible)
        {
            let [x, y, iw, ih] = item.rect.0.map(|v| v as f32 * scale);
            let selected = i == draft.selected;
            let border = div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(iw))
                .h(px(ih))
                .overflow_hidden()
                .border_1()
                .border_color(if selected {
                    rgba(0xfa248cff)
                } else {
                    rgba(0xffffff5f)
                })
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .px_1()
                        .text_size(px(10.))
                        .line_height(px(13.))
                        .bg(rgba(0x121426c5))
                        .child(item.name()),
                )
                .when(selected, |b| {
                    b.child(
                        div()
                            .absolute()
                            .right_0()
                            .bottom_0()
                            .size(px(11.))
                            .bg(rgb(0xfa248c)),
                    )
                });
            area = area.child(border);
        }
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let start = bounds.clone();
        let moving = bounds.clone();
        area.child(
            canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |d, ev: &MouseDownEvent, w, cx| {
                if let Some(e) = &mut d.designer.draft {
                    e.press(
                        point_in_layout(ev.position, start.get()),
                        14. / scale,
                        w,
                        cx,
                    );
                    cx.notify();
                }
            }),
        )
        .on_mouse_move(cx.listener(move |d, ev: &MouseMoveEvent, _, cx| {
            if let Some(e) = &mut d.designer.draft
                && e.drag.is_some()
            {
                if ev.pressed_button == Some(MouseButton::Left) {
                    e.drag(point_in_layout(ev.position, moving.get()));
                    cx.notify();
                } else {
                    e.drag = None;
                }
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|d, _, _, _| {
                if let Some(e) = &mut d.designer.draft {
                    e.drag = None;
                }
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|d, _, _, _| {
                if let Some(e) = &mut d.designer.draft {
                    e.drag = None;
                }
            }),
        )
    }
    fn stage_tools(&self, draft: &Draft, cx: &Context<Self>) -> Div {
        use super::Action::*;
        let mut tools = col().w_full().gap_2().flex_none();
        let layers =
            band()
                .child(hint("Layers"))
                .children(draft.data.items.iter().enumerate().map(|(n, item)| {
                    let label = if item.visible {
                        item.name()
                    } else {
                        format!("○ {}", item.name())
                    };
                    button(cx, label, Pick(n)).when(n == draft.selected, |b| b.bg(rgb(ACCENT)))
                }));
        tools = tools.child(layers);
        if let Some(item) = draft.data.items.get(draft.selected) {
            let [x, y, w, h] = item.rect.0;
            tools = tools.child(
                band()
                    .child(hint(format!("{x}, {y}    {w} × {h}")))
                    .child(button(cx, "Center", Center))
                    .child(button(cx, "Fill", Expand))
                    .child(button(cx, "Back", Move(-1)))
                    .child(button(cx, "Forward", Move(1)))
                    .child(button(cx, if item.visible { "Hide" } else { "Show" }, Hide))
                    .child(button(cx, "Copy", Copy))
                    .child(button(cx, "Remove", Remove)),
            );
            use super::options::Change as C;
            let o = &item.options;
            let control = |title: &str, change: C, active: bool| {
                button(cx, title, Configure(change)).when(active, |b| b.bg(rgb(ACCENT)))
            };
            if matches!(
                item.kind,
                Kind::Current | Kind::Next | Kind::Notes | Kind::NextNotes
            ) {
                let mut source = band()
                    .child(hint("Slide offset"))
                    .child(control("−", C::Offset(-1), false))
                    .child(hint(format!("{:+}", item.offset())))
                    .child(control("+", C::Offset(1), false));
                if matches!(item.kind, Kind::Current | Kind::Next) {
                    source = source
                        .child(hint("Text box"))
                        .child(control("−", C::Box(-1), false))
                        .child(hint(if o.number == 0 {
                            "All".into()
                        } else {
                            o.number.to_string()
                        }))
                        .child(control("+", C::Box(1), false));
                    if item.offset() != 0 {
                        source = source
                            .child(hint("Lines"))
                            .child(control("−", C::Lines(-1), false))
                            .child(hint(if o.lines == 0 {
                                "All".into()
                            } else {
                                o.lines.to_string()
                            }))
                            .child(control("+", C::Lines(1), false));
                    }
                    source = source
                        .child(control("Keep style", C::KeepStyle, o.keep_style))
                        .child(control("Include media", C::Media, o.media));
                    if !o.keep_style && o.number == 0 {
                        source = source.child(control("Invert boxes", C::Invert, o.invert));
                    }
                }
                tools = tools.child(source);
            }
            if item.kind == Kind::Clock {
                tools = tools.child(band().child(hint("Clock")).child(control(
                    o.clock_name(),
                    C::Clock,
                    false,
                )));
            }
            if item.kind == Kind::Position {
                let mut tracker = band()
                    .child(hint("Progress"))
                    .child(control(o.tracker_name(), C::Tracker, false))
                    .child(control("Accent", C::Accent, false).text_color(rgb(o.accent())));
                if o.tracker_name() == "Groups" {
                    tracker = tracker
                        .child(control(
                            "Initials",
                            C::Short,
                            o.tracker["oneLetter"] == true,
                        ))
                        .child(control(
                            "Child progress",
                            C::Child,
                            o.tracker["childProgress"] == true,
                        ));
                }
                if o.tracker_name() == "Project" {
                    tracker = tracker.child(control(
                        o.tracker["projectMetadata"].as_str().unwrap_or("name"),
                        C::Project,
                        false,
                    ));
                }
                tools = tools.child(tracker);
            }
            if item.kind == Kind::Label {
                tools = tools.child(Input::new(&draft.text));
            }
            if matches!(item.kind, Kind::Current | Kind::Next) {
                tools = tools.child(crate::chords::stage_controls(item.chords, cx));
            }
            if item.kind == Kind::Timer {
                let mut options = band().child(hint("Timer")).child(
                    button(cx, "Auto", ChooseTimer(None))
                        .when(item.timer.is_none(), |b| b.bg(rgb(ACCENT))),
                );
                let mut missing = item.timer.is_some();
                for (id, name) in self.planner.timer_choices() {
                    let active = item.timer.as_deref() == Some(id);
                    missing &= !active;
                    options = options.child(
                        button(cx, name, ChooseTimer(Some(id.to_owned())))
                            .when(active, |b| b.bg(rgb(ACCENT))),
                    );
                }
                if missing {
                    options = options.child(hint("Select a replacement timer"));
                }
                tools = tools.child(options);
            }
            if item.kind != Kind::Output {
                tools = tools.child(
                    band()
                        .child(button(cx, "−", Size(-4)))
                        .child(hint(format!("{} px", item.size)))
                        .child(button(cx, "+", Size(4)))
                        .child(button(cx, "Bold", Bold).when(item.bold, |b| b.bg(rgb(ACCENT))))
                        .child(button(cx, format!("Align {}", item.align), Align))
                        .child(control(o.vertical_name(), C::Vertical, false))
                        .child(control(
                            if o.fixed { "Fixed size" } else { "Fit text" },
                            C::Fit,
                            o.fixed,
                        ))
                        .child(control("Box color", C::Panel, o.panel.is_some()))
                        .child(palette(cx, true, item.fg)),
                );
            }
        }
        use super::options::Header as H;
        let labels = &draft.data.labels;
        tools
            .child(
                band()
                    .child(hint("Layout"))
                    .child(
                        button(cx, "Labels", Header(H::Labels))
                            .when(labels.enabled, |b| b.bg(rgb(ACCENT))),
                    )
                    .when(labels.enabled, |bar| {
                        bar.child(
                            button(cx, "Label color", Header(H::Color))
                                .text_color(rgb(labels.color)),
                        )
                        .child(
                            button(cx, "Show on empty", Header(H::Empty))
                                .when(labels.empty, |b| b.bg(rgb(ACCENT))),
                        )
                    }),
            )
            .child(palette(cx, false, draft.data.background))
            .child(
                band()
                    .child(hint("Add"))
                    .children(Kind::ALL.map(|k| button(cx, format!("+ {}", k.name()), Add(k)))),
            )
    }
}
