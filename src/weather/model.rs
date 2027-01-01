use crate::locale::tr;
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, Days, Local, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value as V;

const POINTS: usize = 384;
pub(super) const LIMIT: usize = 2 * 1024 * 1024;
fn numeric(v: &V) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|n| n.is_finite())
}
/// MET requests accept up to four decimal places. Quantize once so
/// operator confirmation, cache keys and the outgoing URI always agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    lat: i32,
    lon: i32,
    pub altitude: i32,
}
impl Place {
    pub(super) fn read(v: &V) -> Result<Self> {
        let lat = numeric(&v["latitude"]).context("Enter latitude")?;
        let lon = numeric(&v["longitude"]).context("Enter longitude")?;
        let alt = if v["altitude"].is_null() {
            0.
        } else {
            numeric(&v["altitude"]).context("Invalid altitude")?
        };
        ensure!(
            (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon),
            "Latitude must be within ±90 and longitude within ±180"
        );
        ensure!(
            (-500.0..=9000.0).contains(&alt) && alt.fract() == 0.,
            "Enter whole metres from −500 to 9000"
        );
        let place = Self {
            lat: (lat * 10_000.).round() as i32,
            lon: (lon * 10_000.).round() as i32,
            altitude: alt as i32,
        };
        ensure!(
            (place.lat, place.lon) != (0, 0),
            "Enter a forecast location first"
        );
        Ok(place)
    }
    pub fn lat(self) -> f64 {
        self.lat as f64 / 10_000.
    }
    pub fn lon(self) -> f64 {
        self.lon as f64 / 10_000.
    }
    pub fn describe(self) -> String {
        let mut s = format!("{:.4}, {:.4}", self.lat(), self.lon());
        if self.altitude != 0 {
            s.push_str(&format!(" • {} m", self.altitude));
        }
        s
    }
    pub fn url(self) -> String {
        let mut u = format!(
            "https://api.met.no/weatherapi/locationforecast/2.0/complete?lat={:.4}&lon={:.4}",
            self.lat(),
            self.lon()
        );
        if self.altitude != 0 {
            u.push_str(&format!("&altitude={}", self.altitude));
        }
        u
    }
}

// Store only the data shown by the slide. No path, source coordinates,
// account identifiers, links or provider-specific extensions are retained.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Point(pub i64, pub f64, pub Option<f64>, pub String);
#[derive(Clone, Debug, Serialize)]
pub(super) struct Forecast {
    pub updated: i64,
    pub points: Vec<Point>,
}
fn timestamp(v: &V) -> Option<i64> {
    Some(DateTime::parse_from_rfc3339(v.as_str()?).ok()?.timestamp())
}
fn valid_time(t: i64) -> bool {
    (946684800..=7258118400).contains(&t)
}
fn code_ok(s: &str) -> bool {
    s.len() <= 64 && s.bytes().all(|c| c.is_ascii_lowercase() || c == b'_')
}
impl Forecast {
    fn check(self) -> Result<Self> {
        ensure!(
            valid_time(self.updated) && !self.points.is_empty() && self.points.len() <= POINTS,
            "Invalid weather series"
        );
        let mut last = None;
        for Point(t, temp, wind, code) in &self.points {
            ensure!(
                valid_time(*t) && last.is_none_or(|l| l < *t),
                "Forecast times must increase"
            );
            ensure!(
                (-120.0..=90.0).contains(temp)
                    && wind.is_none_or(|v| (0.0..=200.0).contains(&v))
                    && code_ok(code),
                "Invalid forecast reading"
            );
            last = Some(*t);
        }
        Ok(self)
    }
    pub fn embedded(v: &V) -> Option<Self> {
        let rows = v["points"].as_array()?;
        if rows.len() > POINTS {
            return None;
        }
        let points = rows
            .iter()
            .map(|p| {
                if !p.as_array().is_some_and(|v| v.len() == 4) || !code_ok(p[3].as_str()?) {
                    return None;
                }
                Point::deserialize(p).ok()
            })
            .collect::<Option<_>>()?;
        Self {
            updated: v["updated"].as_i64()?,
            points,
        }
        .check()
        .ok()
    }
    pub fn met(bytes: &[u8], place: Option<Place>, remote: bool) -> Result<Self> {
        ensure!(bytes.len() <= LIMIT, "Forecast exceeds 2 MiB");
        let v: V = serde_json::from_slice(bytes).context("Invalid MET forecast JSON")?;
        let geo = &v["geometry"]["coordinates"];
        if let Some(expected) = place
            && (remote || !geo.is_null())
        {
            let lat = geo[1].as_f64().context("Missing forecast latitude")?;
            let lon = geo[0].as_f64().context("Missing forecast longitude")?;
            ensure!(
                (expected.lat() - lat).abs() <= 0.05 && (expected.lon() - lon).abs() <= 0.05,
                "Forecast coordinates differ from the selected location"
            );
        }
        let p = &v["properties"];
        let units = &p["meta"]["units"];
        ensure!(
            units["air_temperature"] == "celsius"
                && (units["wind_speed"].is_null() || units["wind_speed"] == "m/s"),
            "Expected MET Celsius and m/s units"
        );
        let updated =
            timestamp(&p["meta"]["updated_at"]).context("Invalid forecast update time")?;
        let series = p["timeseries"].as_array().context("No MET timeseries")?;
        ensure!(series.len() <= POINTS, "Too many forecast readings");
        let mut points = Vec::with_capacity(series.len());
        for row in series {
            let t = timestamp(&row["time"]).context("Invalid forecast time")?;
            let data = &row["data"];
            let details = &data["instant"]["details"];
            if details["air_temperature"].is_null() {
                continue;
            }
            let temp = details["air_temperature"]
                .as_f64()
                .context("Invalid temperature")?;
            let wind = if details["wind_speed"].is_null() {
                None
            } else {
                ensure!(units["wind_speed"] == "m/s", "Expected wind speed in m/s");
                Some(
                    details["wind_speed"]
                        .as_f64()
                        .context("Invalid wind speed")?,
                )
            };
            let code = ["next_1_hours", "next_6_hours", "next_12_hours"]
                .iter()
                .find_map(|k| data[*k]["summary"]["symbol_code"].as_str())
                .unwrap_or("");
            points.push(Point(t, temp, wind, code.to_owned()));
        }
        Self { updated, points }.check()
    }
    fn near(&self, t: i64) -> &Point {
        let i = self.points.partition_point(|v| v.0 < t);
        let next = &self.points[i.min(self.points.len() - 1)];
        let prev = &self.points[i.saturating_sub(1)];
        if prev.0.abs_diff(t) <= next.0.abs_diff(t) {
            prev
        } else {
            next
        }
    }
    pub fn slots<T: TimeZone>(&self, now: DateTime<T>, long: bool) -> Vec<(String, &Point)> {
        let current = self.near(now.timestamp());
        let archived = current.0.abs_diff(now.timestamp()) > 3 * 3600;
        let tz = now.timezone();
        let anchor = if archived {
            tz.timestamp_opt(self.points[0].0, 0).single().unwrap()
        } else {
            now
        };
        let mut slots = vec![];
        for i in 0usize..4 {
            let t = if i == 0 {
                anchor.timestamp()
            } else if long {
                let Some(day) = anchor.date_naive().checked_add_days(Days::new(i as u64)) else {
                    continue;
                };
                let Some(noon) = tz
                    .from_local_datetime(&day.and_hms_opt(12, 0, 0).unwrap())
                    .earliest()
                else {
                    continue;
                };
                noon.timestamp()
            } else {
                // The first reading is current, followed by the next whole
                // hour plus three, six and eleven elapsed hours respectively.
                anchor.timestamp() - i64::from(anchor.minute() * 60 + anchor.second())
                    + [0, 4, 7, 12][i] * 3600
            };
            let p = self.near(t);
            if p.0.abs_diff(t) > if long || i == 0 { 10800 } else { 1800 }
                || slots
                    .last()
                    .is_some_and(|(_, last): &(String, &Point)| last.0 >= p.0)
            {
                continue;
            }
            let local = tz.timestamp_opt(p.0, 0).single().unwrap();
            let label = if archived {
                if long {
                    format!("{:02}/{:02}", local.month(), local.day())
                } else {
                    local
                        .time()
                        .format(crate::welcome::clock::pattern(false))
                        .to_string()
                }
            } else if long {
                tr(match i {
                    0 => "Today",
                    1 => "Tomorrow",
                    _ => [
                        "Monday",
                        "Tuesday",
                        "Wednesday",
                        "Thursday",
                        "Friday",
                        "Saturday",
                        "Sunday",
                    ][local.weekday().num_days_from_monday() as usize],
                })
                .to_string()
            } else if i == 0 {
                tr("Now").to_string()
            } else {
                local
                    .time()
                    .format(crate::welcome::clock::pattern(false))
                    .to_string()
            };
            slots.push((label, p));
        }
        slots
    }
    pub fn credit(&self) -> String {
        let d = DateTime::<Utc>::from_timestamp(self.updated, 0)
            .unwrap()
            .with_timezone(&Local);
        format!(
            "Data from MET Norway   ·   {}",
            d.format(crate::welcome::clock::date_pattern())
        )
    }
}
pub(super) fn number(x: f64) -> String {
    let n = (x * 10.).round() / 10.;
    if n == 0. { "0".into() } else { n.to_string() }
}
pub(super) fn temperature(x: f64, f: bool) -> String {
    if f {
        format!("{}° F", number(x * 1.8 + 32.))
    } else {
        format!("{}° C", number(x))
    }
}
