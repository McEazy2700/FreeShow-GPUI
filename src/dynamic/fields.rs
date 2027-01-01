use super::*;

struct Section {
    title: String,
    notes: String,
    time: String,
}
pub(super) struct ProjectInfo {
    names: Vec<String>,
    name_index: usize,
    sections: Vec<Section>,
    // Sorted by local clock and service order. Duplicates keep the first
    // section at that time, as in FreeShow's closestPassedId lookup.
    schedule: Vec<(chrono::NaiveTime, usize)>,
    current: usize,
    item: usize,
    count: usize,
}
impl ProjectInfo {
    pub fn new(p: &Project, index: usize) -> Self {
        let mut info = Self {
            names: Vec::with_capacity(p.shows.len()),
            name_index: 0,
            sections: vec![],
            schedule: vec![],
            current: 0,
            item: 0,
            count: 0,
        };
        let store = p.interchange_data.as_deref().unwrap_or(&V::Null);
        for (i, show) in p.shows.iter().enumerate() {
            info.entries(&store["entries"][&show.key]["before"]);
            info.count += 1;
            if i == index {
                info.name_index = info.names.len();
                info.current = info.sections.len().saturating_sub(1);
                info.item = info.count;
            }
            info.names.push(show.name().into());
        }
        info.entries(&store["after"]);
        info.schedule.sort_unstable();
        info.schedule.dedup_by_key(|(at, _)| *at);
        info
    }
    fn entries(&mut self, entries: &V) {
        for entry in array(entries) {
            self.count += 1;
            if entry["type"] == "section" {
                let time = scalar(&entry["data"]["time"]);
                if let Some(at) = clock::parse(&time) {
                    self.schedule.push((at, self.sections.len()));
                }
                self.sections.push(Section {
                    title: scalar(&entry["name"]),
                    notes: scalar(&entry["notes"]),
                    time,
                });
            } else if entry.is_object() {
                // Opaque project rows occupy a place in show_name offsets,
                // but paths, service data and private titles are not labels.
                self.names.push(String::new());
            }
        }
    }
    fn active(&self, now: chrono::NaiveTime) -> usize {
        if self.schedule.is_empty() {
            return self.current;
        }
        let passed = self.schedule.partition_point(|(at, _)| *at <= now);
        if passed == 0 {
            return 0;
        }
        self.schedule[passed - 1].1
    }
}
fn cue_index(show: &Show, index: usize, offset: isize) -> Option<usize> {
    let mut n = index.checked_add_signed(offset)?;
    if offset != 0 {
        while show.cues.get(n)?.disabled {
            n = n.checked_add_signed(offset)?;
        }
    }
    show.cues.get(n).map(|_| n)
}
fn group(show: &Show, index: usize, offset: isize) -> Option<Range<usize>> {
    let cues = &show.cues;
    let mut first = index;
    while first > 0 && cues[first].child {
        first -= 1;
    }
    let mut count = offset.unsigned_abs();
    loop {
        let mut end = first + 1;
        while cues.get(end).is_some_and(|c| c.child) {
            end += 1;
        }
        if count == 0 {
            return Some(first..end);
        }
        if offset < 0 {
            let prev = first.checked_sub(1)?;
            first = prev;
            while first > 0 && cues[first].child {
                first -= 1;
            }
            if cues[first..=prev].iter().any(|c| !c.disabled) {
                count -= 1;
            }
        } else {
            first = end;
            cues.get(first)?;
            if cues[first..]
                .iter()
                .enumerate()
                .take_while(|(i, c)| *i == 0 || c.child)
                .any(|(_, c)| !c.disabled)
            {
                count -= 1;
            }
        }
    }
}
fn show_text(show: &Show, indices: Range<usize>, divider: &str) -> String {
    join(show.cues[indices].iter().map(|c| c.text.as_str()), divider)
}
impl Resolver<'_> {
    pub(super) fn exact_name(&self, key: &str) -> bool {
        if key.starts_with("#var:") {
            return true;
        }
        if key.starts_with('$') || key.starts_with("variable_") {
            return self.exact_variable(key);
        }
        if let Some(name) = key.strip_prefix("timer_") {
            return clock::exact_timer(self, name);
        }
        if let Some(name) = key.strip_prefix("meta_") {
            return self.meta(name).is_some();
        }
        (key.starts_with("txt_") || key.starts_with("rss_"))
            && self.snapshots().iter().any(|map| !map[key].is_null())
    }
    fn meta(&self, field: &str) -> Option<&V> {
        self.source.show.data["meta"]
            .as_object()?
            .iter()
            .find(|(name, _)| normalized(name) == field)
            .map(|(_, value)| value)
    }
    fn project_value(&self, key: &str, offset: isize) -> Option<String> {
        let s = self.source;
        if key == "show_name" && offset == 0 {
            return Some(s.show.name().into());
        }
        let p = self.context.as_deref()?;
        let section = |n: isize| {
            let at = p.active(self.now.time()).checked_add_signed(n)?;
            p.sections.get(at)
        };
        Some(match key {
            "show_name" | "show_name_next" => p
                .name_index
                .checked_add_signed(if key == "show_name_next" { 1 } else { offset })
                .and_then(|i| p.names.get(i))
                .cloned()
                .unwrap_or_default(),
            "project_item_number" => p.item.to_string(),
            "project_items_count" => p.count.to_string(),
            "project_section" | "project_section_next" => {
                section(if key.ends_with("_next") { 1 } else { offset })
                    .map(|s| s.title.clone())
                    .unwrap_or_default()
            }
            "project_section_notes" => section(offset).map(|s| s.notes.clone()).unwrap_or_default(),
            "project_section_time" | "project_section_time_next" => {
                section(if key.ends_with("_next") { 1 } else { offset })
                    .map(|s| s.time.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "00:00".into())
            }
            "project_section_time_until_next" => clock::duration(
                section(offset + 1)
                    .and_then(|s| clock::until(&s.time, self.now))
                    .unwrap_or_default()
                    .unsigned_abs(),
            ),
            _ => return None,
        })
    }
    pub(super) fn value(&mut self, t: &Token<'_>) -> Option<String> {
        let key = t.key;
        if self.external
            && self.desk.is_some_and(|d| d.screen.dynamic.is_none())
            && [
                "project_",
                "active_project_name",
                "show_",
                "layout_",
                "slide_",
                "meta_",
                "scripture",
                "interaction_",
                "exif_",
            ]
            .iter()
            .any(|prefix| key.starts_with(prefix))
        {
            return Some(String::new());
        }
        let index = self.index;
        let show = &self.source.show;
        let offset = match key {
            "slide_text_previous" => -1,
            "slide_group_next"
            | "slide_group_next_color"
            | "slide_notes_next"
            | "slide_text_next" => 1,
            _ => t.offset,
        };
        if key.starts_with('$') || key.starts_with("variable_") || key.starts_with("#var:") {
            return self.variable(t);
        }
        if (key.starts_with("txt_") || key.starts_with("rss_"))
            && let Some(value) = self.desk.and_then(|d| d.feeds.resolve(key, t.slot))
        {
            return Some(value);
        }
        if key.starts_with("interaction_")
            && let Some(value) = self.desk.and_then(|d| d.interaction.resolve(key, t.slot))
        {
            return Some(value);
        }
        if key.starts_with("interaction_") || key.starts_with("txt_") || key.starts_with("rss_") {
            return self.snapshot(key, t);
        }
        if matches!(
            key,
            "slide_text" | "slide_text_current" | "slide_text_previous" | "slide_text_next"
        ) {
            let Some(i) = cue_index(show, index, offset) else {
                return Some(String::new());
            };
            let cue = if self.external {
                self.desk.and_then(|d| {
                    if i == self.source.index {
                        d.screen.current.as_deref()
                    } else if Some(i) == self.source.next {
                        d.screen.next.as_deref()
                    } else {
                        None
                    }
                })
            } else {
                None
            };
            let mut layers = cue
                .unwrap_or(&show.cues[i])
                .layers
                .iter()
                .filter_map(crate::table::plain);
            return if t.slot == 0 {
                Some(join(layers, "\n\n"))
            } else {
                layers
                    .nth(t.slot - 1)
                    .map(str::to_owned)
                    .or_else(|| t.fallback.map(|_| String::new()))
            };
        }
        if t.slot != 0 {
            return t.fallback.map(|_| String::new());
        }
        if key.starts_with("project_") || matches!(key, "show_name" | "show_name_next") {
            return self.project_value(key, offset);
        }
        let cue = || cue_index(show, index, offset).map(|i| &show.cues[i]);
        Some(match key {
            "layout_slides" => show.cues.len().to_string(),
            "layout_notes" => scalar(&show.data["layouts"][show.layout()]["notes"]),
            "slide_number" => index
                .saturating_add_signed(offset)
                .saturating_add(1)
                .to_string(),
            "slide_notes" | "slide_notes_next" => {
                cue().map(|c| c.notes.to_string()).unwrap_or_default()
            }
            "slide_group" | "slide_group_next" => {
                cue().map(|c| c.group.clone()).unwrap_or_default()
            }
            "slide_group_color" | "slide_group_next_color" => cue()
                .map(|c| format!("#{:06x}", c.accent))
                .unwrap_or_default(),
            "slide_group_upcoming" | "slide_group_upcoming_color" => group(show, index, 1)
                .map(|range| {
                    let c = &show.cues[range.start];
                    if key.ends_with("_color") {
                        format!("#{:06x}", c.accent)
                    } else {
                        c.group.clone()
                    }
                })
                .unwrap_or_default(),
            "slide_group_text" => group(show, index, offset)
                .map(|range| show_text(show, range, "\n"))
                .unwrap_or_default(),
            "show_text_full" => show_text(show, 0..show.cues.len(), "\n\n"),
            "active_project_name" => self.source.project_name.clone(),
            k if k.starts_with("scripture") => return scripture::field(show, index, k),
            k if k.starts_with("meta_") => self.meta(&k[5..]).map(scalar).unwrap_or_default(),
            k if k.starts_with("time_") => return clock::calendar(k, self.now, offset),
            k if k.starts_with("timer_") => clock::timer(self, t),
            k if k.starts_with("audio_") || k.starts_with("video_") => return self.media(k),
            k if k.starts_with("exif_") => return self.exif(k),
            k if k.starts_with("stream_") => self
                .desk
                .and_then(|d| d.obs.dynamic_stream(k))
                .or_else(|| self.snapshot(k, t))?,
            "outputs_locked" => self.desk?.locked.to_string(),
            "output_windows_active" => self.desk?.outputs.iter().any(Option::is_some).to_string(),
            "stage_output_layout" => self
                .stage_name
                .as_deref()
                .unwrap_or(self.desk?.designer.dynamic_name())
                .to_owned(),
            "active_styles" => self.active_styles(),
            "active_layers" => {
                let d = self.desk?;
                let s = &d.screen;
                let mut names = vec![];
                if !s.hide_bg
                    && (s.motion.is_some() || s.current.as_ref().is_some_and(|c| c.image.is_some()))
                {
                    names.push("background");
                }
                if !s.hide_text && s.current.is_some() {
                    names.push("slide");
                }
                if !s.overlay_layers.empty() {
                    names.push("overlays");
                }
                if d.player.0.is_some() || d.player.1.running() {
                    names.push("audio");
                }
                names.join(", ")
            }
            "log_song_usage" => self.desk.is_some_and(|d| d.usage.enabled()).to_string(),
            _ => return None,
        })
    }
}

impl Resolver<'_> {
    fn snapshots(&self) -> [&V; 4] {
        let s = self.source;
        let show = &s.show.data;
        let manifest = &s.metadata.as_deref().unwrap_or(&V::Null)["manifest"];
        let slide = &show["slides"][&s.show.cues[self.index].id];
        [
            &slide["dynamicValues"],
            &show["dynamicValues"],
            &manifest["dynamicValues"],
            &show["reference"]["data"],
        ]
    }
    fn snapshot(&self, key: &str, t: &Token<'_>) -> Option<String> {
        let known = matches!(
            key,
            "stream_status"
                | "stream_duration"
                | "stream_fps"
                | "stream_bitrate"
                | "stream_recording_duration"
                | "interaction_players"
                | "interaction_players_count"
                | "interaction_question"
                | "interaction_input_options"
                | "interaction_option_percentages"
                | "interaction_time"
                | "interaction_answer"
                | "interaction_player_answers"
                | "interaction_player_answer_latest"
                | "interaction_leaderboard"
        ) || key.starts_with("rss_")
            || key.starts_with("txt_");
        if !known {
            return None;
        }
        for map in self.snapshots() {
            let v = &map[key];
            if v.is_null() {
                continue;
            }
            if let Some(list) = v.as_array() {
                return list
                    .get(t.slot)
                    .map(scalar)
                    .or_else(|| t.fallback.map(|_| String::new()));
            }
            if t.slot == 0 {
                return Some(scalar(v));
            }
        }
        Some(String::new())
    }
    fn active_styles(&self) -> String {
        let Some(d) = self.desk else {
            return String::new();
        };
        let mut list = vec![];
        for (i, h) in d.outputs.iter().enumerate() {
            if h.is_none() {
                continue;
            }
            if let Ok(style) = d.displays.style(i) {
                if d.screen.scripture
                    && let Some(t) = style.scripture
                {
                    list.push(t.name.clone());
                } else if let Some(t) = style.template {
                    list.push(t.name.clone());
                }
            }
        }
        list.sort();
        list.join(", ")
    }
    fn exif(&self, key: &str) -> Option<String> {
        let s = &self.source.show;
        let cue = &s.cues[self.index];
        let id = string(&s.options(cue)["background"]);
        let data = &s.data["media"][id]["exif"];
        let get = |field: &str| {
            for section in [data, &data["exif"], &data["image"], &data["gps"]] {
                if !section[field].is_null() {
                    return scalar(&section[field]);
                }
            }
            String::new()
        };
        let field = match key {
            "exif_datetime" => "DateTimeOriginal",
            "exif_aperture" => "ApertureValue",
            "exif_brightness" => "BrightnessValue",
            "exif_exposure" => "ExposureTime",
            "exif_fnumber" => "FNumber",
            "exif_flash" => "Flash",
            "exif_focallength" => "FocalLength",
            "exif_iso" => "ISO",
            "exif_interopoffset" => "InteropOffset",
            "exif_lightsource" => "LightSource",
            "exif_shutterspeed" => "ShutterSpeedValue",
            "exif_lens" => "LensMake",
            "exif_lensmodel" => "LensModel",
            "exif_software" => "Software",
            "exif_device" => {
                return Some(
                    format!("{} {}", get("Make"), get("Model"))
                        .trim()
                        .to_owned(),
                );
            }
            "exif_gps" => {
                return Some(
                    format!(
                        "{}{} {}{} {}",
                        get("GPSLatitudeRef"),
                        get("GPSLatitude"),
                        get("GPSLongitudeRef"),
                        get("GPSLongitude"),
                        get("GPSAltitude")
                    )
                    .trim()
                    .to_owned(),
                );
            }
            _ => return None,
        };
        Some(get(field))
    }
    fn media(&self, key: &str) -> Option<String> {
        let (kind, field) = key.split_once('_')?;
        let d = self.desk;
        let status = d.and_then(|d| {
            if kind == "video" {
                d.decoder.as_ref().map(|v| v.0.status())
            } else {
                d.player.0.as_ref().map(|a| a.status())
            }
        });
        let deck = d.and_then(|d| {
            (kind == "audio" && status.is_none())
                .then(|| d.player.1.dynamic_deck())
                .flatten()
        });
        let (path, title, pos, len, volume) = if let Some(deck) = deck {
            deck
        } else {
            let path = d
                .filter(|_| status.is_some() && kind == "audio")
                .and_then(|d| d.player.2.as_deref());
            let title = path
                .and_then(|p| p.file_stem())
                .map(|v| v.to_string_lossy().into_owned())
                .unwrap_or_default();
            (
                path,
                title,
                status.map_or(0, |s| s.position_ms),
                status.map_or(0, |s| s.duration_ms),
                status.map_or(100, |s| s.volume),
            )
        };
        match field {
            "time" => return Some(clock::duration(pos / 1000)),
            "duration" => return Some(clock::duration(len / 1000)),
            "countdown" => return Some(clock::duration((len / 1000).saturating_sub(pos / 1000))),
            _ if kind != "audio" => return None,
            "volume" => return Some(volume.to_string()),
            _ => {}
        }
        let manifest = &self.source.metadata.as_deref().unwrap_or(&V::Null)["manifest"];
        let metadata = path
            .and_then(|p| p.to_str())
            .map_or(&V::Null, |p| &manifest["audioMetadata"][p]);
        Some(match field {
            "title" if metadata["title"].is_null() => title,
            "title" | "album" => scalar(&metadata[field]),
            "subtitle" => scalar(&metadata["subtitles"]),
            "genre" => scalar(&metadata["genres"]),
            "year" => scalar(&metadata["date"]),
            "artist" if !metadata["artists"].is_null() => scalar(&metadata["artists"]),
            "artist" => scalar(&metadata["artist"]),
            _ => return None,
        })
    }
}
