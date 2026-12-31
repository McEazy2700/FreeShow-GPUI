use super::{Edit, Request};
use crate::{Cmd, Desk, col, row, ui::button, widget::Widget};
use gpui::{Context, Div, div, prelude::*, px};
use gpui_component::input::Input;

impl Desk {
    pub(crate) fn weather_tools(&self, cx: &Context<Desk>) -> Div {
        use Edit::*;
        use Request::*;
        let mut view = col()
            .gap_1()
            .child(button(cx, "add", "Weather", Cmd::Widget("weather")));
        let mut first = true;
        for layer in self.cue().layers.iter() {
            let Some(Widget::Weather(data)) = layer.widget.as_deref() else {
                continue;
            };
            if first {
                first = false;
                view=view.child(div().text_size(px(12.)).child("Latitude, longitude, optional altitude in metres. Saved coordinates travel with the show."))
                    .child(Input::new(&self.weather.location));
            }
            let i = layer.item;
            let edit = |label: &'static str, op| button(cx, "", label, Cmd::Weather(i, op)).px_1();
            let ask =
                |label: &'static str, op| button(cx, "", label, Cmd::WeatherRequest(i, op)).px_1();
            let location = data
                .place
                .map(|p| p.describe())
                .unwrap_or_else(|| "Offline only".into());
            let mut item = col()
                .gap_1()
                .py_1()
                .child(
                    row()
                        .justify_between()
                        .child(format!("Weather {}", i + 1))
                        .child(button(cx, "delete", "", Cmd::RemoveWidget(i))),
                )
                .child(location)
                .child(
                    row()
                        .flex_wrap()
                        .child(edit("Set location", Location))
                        .when(data.place.is_some(), |v| v.child(ask("Load", Copy))),
                )
                .child(
                    row()
                        .flex_wrap()
                        .child(edit(if data.fahrenheit { "°F" } else { "°C" }, Units))
                        .child(edit(if data.long { "Daily" } else { "Hourly" }, Range))
                        .child(edit("−", Size(-10)))
                        .child(format!("{}%", data.size))
                        .child(edit("+", Size(10))),
                );
            if let Some(forecast) = &data.forecast {
                item = item
                    .child(div().text_size(px(11.)).child(forecast.credit()))
                    .child(edit("Clear forecast", Clear));
            }
            if self.weather.busy {
                item = item.child("Loading forecast…");
            } else if self
                .weather
                .review
                .as_ref()
                .is_some_and(|r| r.item == i && r.current(self))
            {
                if let Some(p) = data.place {
                    item=item.child(div().text_size(px(12.)).child(format!("Send {} to api.met.no over HTTPS and save this forecast in the show? A result under an hour old is reused.",p.describe())))
                        .child(row().flex_wrap().child(ask("Send & save",Confirm).bg(crate::theme::chrome(0x752737))).child(ask("Cancel",Cancel)));
                }
            } else {
                item = item.child(
                    row()
                        .flex_wrap()
                        .child(ask("Embed JSON", Local))
                        .when(data.place.is_some(), |v| {
                            v.child(ask("Review refresh", Review))
                        }),
                );
            }
            view = view.child(item);
        }
        view
    }
}
