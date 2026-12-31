//! FreeShow weather items are read-only snapshots on every render path.
//! The only network entry point is an operator-confirmed editor command.
use crate::{
    Cmd, Desk, Field, field,
    show::{Show, id},
    value,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, PathPromptOptions, Window};
use serde_json::{Value as V, json};
use std::{
    collections::VecDeque,
    io::Read,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
mod fetch;
mod model;
mod render;
#[cfg(test)]
mod tests;
mod view;
use model::{Forecast, Place};

#[derive(Debug, Clone)]
pub struct Weather {
    place: Option<Place>,
    fahrenheit: bool,
    long: bool,
    size: u16,
    forecast: Option<Arc<Forecast>>,
}
impl Weather {
    pub(crate) fn read(item: &V) -> Self {
        let v = &item["weather"];
        Self {
            place: Place::read(v).ok(),
            fahrenheit: v["useFahrenheit"] == true,
            long: v["longRange"] == true,
            size: v["size"]
                .as_f64()
                .or_else(|| v["size"].as_str()?.parse().ok())
                .filter(|v| v.is_finite() && *v > 0.)
                .unwrap_or(100.)
                .round()
                .clamp(10., 200.) as u16,
            forecast: Forecast::embedded(&v["gpuiForecast"]).map(Arc::new),
        }
    }
}
pub(crate) fn item() -> V {
    json!({"id":id(),"type":"weather","weather":{"size":100},"style":"left:110px;top:205px;width:1700px;height:670px;font-size:94px;color:#ffffff;"})
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Edit {
    Location,
    Units,
    Range,
    Size(i16),
    Clear,
    Store,
}
#[derive(Debug, Clone, Copy)]
pub(crate) enum Request {
    Local,
    Review,
    Confirm,
    Cancel,
    Copy,
}
#[derive(Clone)]
struct Target {
    show: Weak<Show>,
    slide: String,
    item: usize,
    place: Option<Place>,
}
impl Target {
    fn current(&self, d: &Desk) -> bool {
        d.page == "Edit"
            && !d.locked
            && d.cue().id == self.slide
            && self
                .show
                .ptr_eq(&Arc::downgrade(&d.project().shows[d.selection.show]))
    }
}
struct Cached {
    place: Place,
    at: Instant,
    data: Arc<Forecast>,
}
#[derive(Default)]
struct Cache(VecDeque<Cached>);
impl Cache {
    fn get(&self, key: Place, now: Instant) -> Option<Arc<Forecast>> {
        self.0
            .iter()
            .find(|c| {
                c.place == key && now.saturating_duration_since(c.at) < Duration::from_secs(3600)
            })
            .map(|c| c.data.clone())
    }
    fn put(&mut self, place: Place, at: Instant, data: Arc<Forecast>) {
        self.0.retain(|v| v.place != place);
        if self.0.len() == 8 {
            self.0.pop_front();
        }
        self.0.push_back(Cached { place, at, data });
    }
}
pub(crate) struct Panel {
    location: Field,
    review: Option<Target>,
    busy: bool,
    cache: Cache,
    ready: Option<Arc<Forecast>>,
    network: Option<Instant>,
}
impl Panel {
    pub(crate) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            location: field("", "Latitude, longitude, metres", 1, w, cx),
            review: None,
            busy: false,
            cache: Cache::default(),
            ready: None,
            network: None,
        }
    }
    pub(crate) fn edit(
        &mut self,
        show: &mut Show,
        c: &crate::Cue,
        i: usize,
        op: Edit,
        cx: &Context<Desk>,
    ) -> Result<()> {
        let item = show.data["slides"][&c.id]["items"]
            .as_array_mut()
            .and_then(|v| v.get_mut(i))
            .context("Missing weather item")?;
        ensure!(
            item["type"] == "weather" && item["locked"] != true,
            "Select an unlocked weather item"
        );
        let data = Weather::read(item);
        ensure!(
            item["weather"].is_null() || item["weather"].is_object(),
            "Invalid weather data"
        );
        let v = &mut item["weather"];
        match op {
            Edit::Location => set_place(v, &value(&self.location, cx))?,
            Edit::Units => v["useFahrenheit"] = json!(!data.fahrenheit),
            Edit::Range => v["longRange"] = json!(!data.long),
            Edit::Size(n) => v["size"] = json!(data.size.saturating_add_signed(n).clamp(10, 200)),
            Edit::Clear => {
                if let Some(m) = v.as_object_mut() {
                    m.remove("gpuiForecast");
                }
            }
            Edit::Store => {
                v["gpuiForecast"] =
                    serde_json::to_value(self.ready.take().context("No weather update")?.as_ref())?
            }
        }
        self.review = None;
        Ok(())
    }
}
fn set_place(v: &mut V, text: &str) -> Result<()> {
    // Commas delimit coordinates. Accept negative numbers but no free-form
    // URL, location service, script or provider-specific query parameters.
    let parts = text.split(',').map(str::trim).collect::<Vec<_>>();
    ensure!(
        matches!(parts.len(), 2 | 3),
        "Use latitude, longitude and optional altitude in metres"
    );
    let p =
        Place::read(&json!({"latitude":parts[0],"longitude":parts[1],"altitude":parts.get(2)}))?;
    if Place::read(v).ok() != Some(p)
        && let Some(obj) = v.as_object_mut()
    {
        obj.remove("gpuiForecast");
    }
    v["latitude"] = json!(p.lat());
    v["longitude"] = json!(p.lon());
    v["altitude"] = json!(p.altitude);
    Ok(())
}
fn import(path: &std::path::Path, p: Option<Place>) -> Result<Forecast> {
    ensure!(
        crate::show::local_file(path)
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json")),
        "Select a local .json forecast"
    );
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= model::LIMIT as u64,
        "Choose a local JSON file up to 2 MiB"
    );
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(model::LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    Forecast::met(&bytes, p, false)
}
impl Desk {
    pub(crate) fn weather_guard(&mut self) {
        if self
            .weather
            .review
            .as_ref()
            .is_some_and(|v| !v.current(self))
        {
            self.weather.review = None;
        }
    }
    pub(crate) fn weather_request(
        &mut self,
        i: usize,
        request: Request,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let review = self.weather.review.take();
        if matches!(request, Request::Cancel) {
            return Ok(());
        }
        ensure!(
            !self.locked && self.page == "Edit" && !self.weather.busy,
            "Weather editor unavailable or busy"
        );
        let show = &self.project().shows[self.selection.show];
        let slide = &show.data["slides"][&self.cue().id];
        let item = &slide["items"][i];
        ensure!(
            show.data["locked"] != true
                && slide["locked"] != true
                && item["type"] == "weather"
                && item["locked"] != true,
            "Select an unlocked weather item"
        );
        let target = Target {
            show: Arc::downgrade(show),
            slide: self.cue().id.clone(),
            item: i,
            place: Place::read(&item["weather"]).ok(),
        };
        let resolve = matches!(request, Request::Confirm);
        match request {
            Request::Review => {
                target.place.context("Set the forecast coordinates first")?;
                self.weather.review = Some(target);
                return Ok(());
            }
            Request::Copy => {
                let p = target.place.context("No coordinates to load")?;
                self.weather.location.update(cx, |v, cx| {
                    v.set_value(format!("{}, {}, {}", p.lat(), p.lon(), p.altitude), w, cx)
                });
                return Ok(());
            }
            Request::Confirm => {
                ensure!(
                    review
                        .is_some_and(|r| r.current(self) && r.item == i && r.place == target.place),
                    "Review the forecast coordinates first"
                );
                let place = target.place.context("Missing location")?;
                let now = Instant::now();
                if let Some(saved) = self.weather.cache.get(place, now) {
                    self.weather.ready = Some(saved);
                    self.execute(Cmd::Weather(i, Edit::Store), w, cx)?;
                    self.status = "Reused the confirmed forecast from the last hour".into();
                    return Ok(());
                }
                ensure!(
                    self.weather.network.is_none_or(
                        |at| now.saturating_duration_since(at) >= Duration::from_secs(10)
                    ),
                    "Wait 10 seconds before another MET request"
                );
                self.weather.network = Some(now);
            }
            Request::Local => {}
            Request::Cancel => unreachable!(),
        }
        self.weather.busy = true;
        let prompt = (!resolve).then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Embed MET forecast JSON".into()),
            })
        });
        let place = target.place;
        let executor = cx.background_executor().clone();
        cx.spawn_in(w, async move |this, cx| {
            let result = if let Some(prompt) = prompt {
                match prompt.await {
                    Ok(Ok(Some(files))) => Some(
                        executor
                            .spawn(async move {
                                import(files.first().context("Choose a forecast")?, place)
                            })
                            .await,
                    ),
                    Ok(Err(_)) => Some(Err(anyhow::anyhow!("Could not open forecast chooser"))),
                    _ => None,
                }
            } else {
                Some(
                    executor
                        .spawn(async move {
                            fetch::refresh(place.context("Missing confirmed forecast coordinates")?)
                        })
                        .await,
                )
            };
            let _ = this.update_in(cx, |d, w, cx| {
                d.weather.busy = false;
                let applied = (|| -> Result<()> {
                    let Some(result) = result else { return Ok(()) };
                    let data = Arc::new(result?);
                    ensure!(target.current(d), "Slide changed. Forecast discarded.");
                    if resolve && let Some(key) = place {
                        d.weather.cache.put(key, Instant::now(), data.clone());
                    }
                    d.weather.ready = Some(data);
                    d.execute(Cmd::Weather(i, Edit::Store), w, cx)?;
                    d.status =
                        "Forecast saved to slide. Present it again to update the output.".into();
                    Ok(())
                })();
                d.weather.ready = None;
                if let Err(e) = applied {
                    d.status = e.to_string();
                }
                d.sync(cx);
            });
        })
        .detach();
        Ok(())
    }
}
