use super::{Cache, Edit, Request, Weather, model::*, set_place};
use crate::{Cmd, Desk, Show, widget::Widget};
use chrono::{TimeZone, Utc};
use serde_json::{Value as V, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn fixture() -> V {
    json!({"type":"Feature","geometry":{"type":"Point","coordinates":[3.25,0,0]},
       "properties":{"meta":{"updated_at":"2025-10-20T20:20:00Z","units":{"air_temperature":"celsius","wind_speed":"m/s"}},
       "timeseries":[
        {"time":"2025-10-20T22:00:00+01:00","data":{
            "instant":{"details":{"air_temperature":5.4,"wind_speed":1.8}},
            "next_1_hours":{"summary":{"symbol_code":"clearsky_night"}},
            "next_6_hours":{"summary":{"symbol_code":"heavyrain"}}}},
        {"time":"2025-10-20T22:00:00Z","data":{
            "instant":{"details":{"air_temperature":-1.1}},
            "next_6_hours":{"summary":{"symbol_code":"lightsnow"}}}}
       ]},"path":"C:/private/forecast.json","private":{"value":"NEVER EMBED"}})
}
fn place() -> Place {
    Place::read(&json!({"latitude":0,"longitude":3.25})).unwrap()
}
fn parse(v: &V) -> anyhow::Result<Forecast> {
    Forecast::met(&serde_json::to_vec(v)?, Some(place()), true)
}

#[test]
fn local_file_sanitizes_metadata_and_renders_fahrenheit_without_mutating_values() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("forecast.json");
    std::fs::write(&path, fixture().to_string()).unwrap();
    let forecast = super::import(&path, Some(place())).unwrap();
    assert_eq!(forecast.points[0].3, "clearsky_night");
    assert_eq!(forecast.points[1].3, "lightsnow");
    assert_eq!(forecast.points[1].2, None);
    assert_eq!(temperature(forecast.points[0].1, true), "41.7° F");
    assert_eq!(temperature(forecast.points[0].1, false), "5.4° C");
    assert_eq!(temperature(-40., true), "-40° F");
    let bytes = serde_json::to_string(&forecast).unwrap();
    assert!(!bytes.contains("path") && !bytes.contains("NEVER") && !bytes.contains("coordinates"));
    assert!(Forecast::embedded(&serde_json::from_str(&bytes).unwrap()).is_some());
}
#[test]
fn reject_mismatches_external_symbols_duplicate_rows_and_bad_units() {
    for (path, value) in [
        ("/geometry/coordinates/0", json!(-140.)),
        (
            "/properties/timeseries/0/data/next_1_hours/summary/symbol_code",
            json!("../secret.svg"),
        ),
        (
            "/properties/timeseries/1/time",
            json!("2025-10-20T21:00:00Z"),
        ),
        (
            "/properties/meta/units/air_temperature",
            json!("fahrenheit"),
        ),
        (
            "/properties/timeseries/1/data/instant/details/air_temperature",
            json!(5000),
        ),
    ] {
        let mut f = fixture();
        *f.pointer_mut(path).unwrap() = value;
        assert!(parse(&f).is_err(), "{path}");
    }
    assert!(Forecast::met(&vec![0; LIMIT + 1], None, false).is_err());
    assert!(
        Forecast::embedded(&json!({"updated":1760000000,"points":vec![V::Null;385]})).is_none()
    );
}
#[test]
fn hourly_schedule_and_daily_noon_use_local_time_across_dst() {
    let tz = chrono_tz::America::New_York;
    let now = tz.with_ymd_and_hms(2025, 3, 8, 22, 12, 0).unwrap();
    let start = now.timestamp() - 12 * 60;
    let forecast = Forecast {
        updated: start,
        points: (0..=100)
            .map(|i| Point(start + i * 3600, i as f64, None, "fog".into()))
            .collect(),
    };
    let hours = forecast.slots(now, false);
    assert_eq!(hours.len(), 4);
    assert_eq!(hours[1].0, "03:00");
    assert_eq!(hours[2].1.1, 7.);
    assert_eq!(hours[3].1.1, 12.);
    let days = forecast.slots(now, true);
    assert_eq!(
        days.iter().map(|(_, p)| p.1).collect::<Vec<_>>(),
        vec![0., 13., 37., 61.]
    );
    let old = forecast.slots(Utc.with_ymd_and_hms(2026, 3, 9, 5, 12, 0).unwrap(), false);
    assert_eq!(old[0].0, "03:00");
}
#[test]
fn location_validation_and_updates_invalidate_only_changed_forecasts() {
    for text in [
        "12,181",
        "-91,5",
        "NaN,10",
        "1,inf",
        "0,0",
        "1,1,10.1",
        "0,1,2,3",
        "12,http://localhost",
    ] {
        assert!(set_place(&mut V::Null, text).is_err(), "{text}");
    }
    let mut data =
        json!({"latitude":0,"longitude":3.25,"gpuiForecast":{"keep":true},"extension":20});
    set_place(&mut data, "0,3.250009").unwrap();
    assert_eq!(data["gpuiForecast"]["keep"], true);
    set_place(&mut data, "10,0,450").unwrap();
    assert_eq!(data["altitude"], 450);
    assert!(data["gpuiForecast"].is_null());
    assert_eq!(data["extension"], 20);
}
#[test]
fn cache_bounds_and_one_hour_cutoff() {
    let mut cache = Cache::default();
    let now = Instant::now();
    let data = Arc::new(parse(&fixture()).unwrap());
    cache.put(place(), now, data.clone());
    assert!(
        cache
            .get(place(), now + Duration::from_secs(3599))
            .is_some()
    );
    assert!(
        cache
            .get(place(), now + Duration::from_secs(3600))
            .is_none()
    );
    for n in 1..=9 {
        cache.put(
            Place::read(&json!({"latitude":n,"longitude":0})).unwrap(),
            now,
            data.clone(),
        );
    }
    assert_eq!(cache.0.len(), 8);
    assert!(cache.get(place(), now).is_none());
}
#[test]
fn freeshow_import_keeps_settings_without_fetching_or_reading_untrusted_sources() {
    let mut show = Show::new("Weather", &[("A", "")]);
    let id = show.cues[0].id.clone();
    let widget = json!({"type":"weather","weather":{"size":145,"longitude":3.25,"latitude":0,"altitude":10,"future":"unknown","longRange":true,"useFahrenheit":true,"url":"file://private"}});
    show.data["slides"][id]["items"]
        .as_array_mut()
        .unwrap()
        .push(widget);
    let raw = String::from_utf8(show.export().unwrap()).unwrap();
    let parsed = Show::parse(&raw).unwrap();
    let Some(Widget::Weather(Weather {
        size,
        fahrenheit,
        long,
        forecast,
        ..
    })) = parsed.cues[0].layers[1].widget.as_deref()
    else {
        panic!("Missing weather widget")
    };
    assert_eq!(*size, 145);
    assert!(*fahrenheit && *long && forecast.is_none());
    assert_eq!(parsed.export().unwrap(), raw.as_bytes());
}
impl Desk {
    pub(crate) fn exercise_weather(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        assert!(crate::operator::DATA.get().is_some());
        match step {
            0 => {
                if self.locked {
                    self.handle(Cmd::Lock, w, cx);
                }
                self.handle(Cmd::New, w, cx);
                self.handle(Cmd::Widget("weather"), w, cx);
                self.weather
                    .location
                    .update(cx, |f, cx| f.set_value("0,3.25", w, cx));
                self.handle(Cmd::Weather(1, Edit::Location), w, cx);
                self.handle(Cmd::WeatherRequest(1, Request::Review), w, cx);
                assert!(self.weather.review.is_some());
                self.handle(Cmd::WeatherRequest(1, Request::Cancel), w, cx);
                assert!(self.weather.review.is_none());
                assert!(
                    self.execute(Cmd::WeatherRequest(1, Request::Confirm), w, cx)
                        .is_err()
                );
                assert!(self.weather.network.is_none());
            }
            1 => {
                let data = Arc::new(parse(&fixture()).unwrap());
                self.weather.cache.put(place(), Instant::now(), data);
                self.handle(Cmd::WeatherRequest(1, Request::Review), w, cx);
                self.handle(Cmd::WeatherRequest(1, Request::Confirm), w, cx);
                self.handle(Cmd::Weather(1, Edit::Units), w, cx);
                self.handle(Cmd::Weather(1, Edit::Range), w, cx);
                let Some(Widget::Weather(data)) = self.cue().layers[1].widget.as_deref() else {
                    panic!("No weather")
                };
                assert!(data.forecast.is_some() && data.long && data.fahrenheit);
                assert!(self.weather.network.is_none());
                self.handle(Cmd::Page("Show"), w, cx);
                self.handle(Cmd::Take(0), w, cx);
            }
            _ => {
                self.handle(Cmd::Page("Edit"), w, cx);
                self.handle(Cmd::Weather(1, Edit::Clear), w, cx);
                self.handle(Cmd::RemoveWidget(1), w, cx);
                assert_eq!(self.cue().layers.len(), 1);
                self.handle(Cmd::Page("Show"), w, cx);
                self.handle(Cmd::Remove, w, cx);
                self.weather.cache = Default::default();
            }
        }
    }
}
