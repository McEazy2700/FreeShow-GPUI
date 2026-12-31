use super::{
    Action, Panel, current,
    store::{DEFAULT, MAX_PROFILES},
};
use crate::{Cmd, Desk, col, row, theme::chrome, ui::button};
use gpui::{Context, Div, FontWeight, Stateful, div, prelude::*, px};
use gpui_component::input::Input;

impl Desk {
    pub(crate) fn profile_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        let launch = current();
        if launch.active.is_none() && launch.warning.is_none() {
            return head;
        }
        head.child(
            button(
                cx,
                "",
                format!("Profile • {}", launch.name()),
                Cmd::Page("Profiles"),
            )
            .h_full()
            .max_w(px(180.))
            .text_color(chrome(if launch.warning.is_some() {
                0xffdc96
            } else {
                0x88dfca
            })),
        )
    }
    pub(crate) fn profile_settings(&self, cx: &Context<Self>) -> Stateful<Div> {
        button(
            cx,
            "settings",
            format!("{}  •  {}", crate::locale::tr("Profiles"), current().name()),
            Cmd::Page("Profiles"),
        )
    }
    pub(crate) fn profiles_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let Some(p) = self.profiles.as_ref() else {
            return main;
        };
        let launch = current();
        let mut list=col().id("profile-list").size_full().overflow_y_scroll().p_3().gap_3()
            .child(row().gap_2().flex_none()
                .child(button(cx,"back","Settings",Cmd::Page("Settings")))
                .child(div().text_color(chrome(0xff54b0)).font_weight(FontWeight::BOLD).child(crate::locale::tr("Local profiles")))
                .child(div().flex_1())
                .child(button(cx,"refresh","Reload",Cmd::Profile(Action::Reload))))
            .child(format!("Using {} now",launch.name()))
            .child("Each profile has its own library, autosave, settings and control mappings. Files you open or export elsewhere stay in place.")
            .child("The current service and live outputs stay on this profile until you close the app. Anyone using this computer account can select a profile.");
        if let Some(issue) = &launch.warning {
            list = list.child(div().text_color(chrome(0xffdc96)).child(issue.clone()));
        }
        if !p.message.is_empty() {
            list = list.child(div().text_color(chrome(0xffdc96)).child(p.message.clone()));
        }
        if let Some(registry) = &p.registry {
            if registry.profiles.len() < MAX_PROFILES {
                list = list.child(
                    row()
                        .flex_none()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(Input::new(&p.name)))
                        .child(
                            button(cx, "add", "Create profile", Cmd::Profile(Action::Create))
                                .bg(chrome(0x2f3542)),
                        ),
                );
            } else {
                list = list.child("The local profile list is full.");
            }
            if !p.unavailable.is_empty() {
                list=list.child(div().text_color(chrome(0xffdc96)).child("Unavailable profiles need their original local folder. Restore it and reload, or choose a different profile for the next launch."));
            }
            list = list
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .child(format!("Next launch  •  {}", registry.selected_name())),
                )
                .child(p.entry("", DEFAULT, registry.next.is_empty(), cx))
                .children(
                    registry.profiles.iter().map(|entry| {
                        p.entry(&entry.id, &entry.name, registry.next == entry.id, cx)
                    }),
                );
        }
        main.child(list)
    }
}

impl Panel {
    fn entry(&self, id: &str, name: &str, next: bool, cx: &Context<Desk>) -> Div {
        let active = current().id() == id;
        let unavailable = self.unavailable.iter().any(|key| key == id);
        let label = if id.is_empty() {
            "Default  •  Original data".to_owned()
        } else {
            name.to_owned()
        };
        let mut entry = row()
            .flex_none()
            .gap_2()
            .p_2()
            .rounded_md()
            .bg(chrome(if active { 0x2f3542 } else { 0x242832 }))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .when(active, |r| {
                r.child(div().text_color(chrome(0x88dfca)).child("Current"))
            });
        entry = if unavailable {
            entry.child(div().text_color(chrome(0xffdc96)).child("Unavailable"))
        } else if next {
            entry.child(div().text_color(chrome(0xff54b0)).child("Next launch"))
        } else {
            entry.child(
                button(
                    cx,
                    "",
                    "Use next launch",
                    Cmd::Profile(Action::Select(id.to_owned())),
                )
                .bg(chrome(0x191923)),
            )
        };
        entry
    }
}
