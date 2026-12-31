//! FreeShow placeholders are plain text. Resolve only from the frozen show,
//! safe project metadata and local playback state. No script or file access.
use crate::{Cue, Desk, Project, Show, V, string};
use chrono::{DateTime, Local};
use std::sync::Arc;

#[derive(Clone)]
pub struct Source {
    show: Arc<Show>,
    index: usize,
    next: Option<usize>,
    project_index: usize,
    count: usize,
    section: String,
    neighbor: [String; 2],
    metadata: Option<Arc<V>>,
    ticking: bool,
}
fn normalized(v: &str) -> String {
    v.split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
        .to_lowercase()
}
fn scalar(v: &V) -> String {
    match v {
        V::String(s) => s.clone(),
        V::Number(n) => n.to_string(),
        V::Bool(b) => b.to_string(),
        V::Array(a) => a
            .iter()
            .filter_map(V::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}
fn duration(seconds: u64) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}
impl Source {
    pub fn new(p: &Project, i: usize, n: usize, with_next: bool) -> Option<Self> {
        let show = p.shows.get(i)?;
        let cue = show.cues.get(n)?;
        let next = if with_next {
            (n + 1..show.cues.len()).find(|&k| !show.cues[k].disabled)
        } else {
            None
        };
        let texts = [
            Some(cue.text.as_str()),
            next.map(|k| show.cues[k].text.as_str()),
        ];
        if !texts.iter().flatten().any(|s| s.contains('{')) {
            return None;
        }
        let ticking = texts.iter().flatten().any(|s| {
            ["{time_", "{timer_", "{video_", "{audio_"]
                .iter()
                .any(|k| s.contains(k))
        });
        let section = (0..=i)
            .rev()
            .find_map(|pos| p.section(pos))
            .unwrap_or_default()
            .to_owned();
        let name = |i| {
            p.shows
                .get(i)
                .map(|s: &Arc<Show>| s.name().to_string())
                .unwrap_or_default()
        };
        Some(Self {
            show: show.clone(),
            index: n,
            next,
            project_index: i,
            count: p.shows.len(),
            section,
            neighbor: [name(i.wrapping_sub(1)), name(i + 1)],
            metadata: p.interchange_data.clone(),
            ticking,
        })
    }
    fn value(
        &self,
        raw: &str,
        index: usize,
        now: DateTime<Local>,
        desk: Option<&Desk>,
    ) -> Option<String> {
        let show = &self.show;
        let (key, fallback) = raw.split_once(['?', '|']).unwrap_or((raw, ""));
        let mut offset = 0isize;
        let key = if let Some(k) = key.rfind(['+', '-'])
            && let Ok(n) = key[k..].parse::<isize>()
        {
            offset = n.clamp(-10000, 10000);
            &key[..k]
        } else {
            key
        };
        let lookup = |ix: isize| index.checked_add_signed(ix).and_then(|n| show.cues.get(n));
        let cue = lookup(offset);
        let value = match key {
            "layout_slides" => show.cues.len().to_string(),
            "layout_notes" => scalar(&show.data["layouts"][show.layout()]["notes"]),
            "slide_number" => index
                .saturating_add_signed(offset)
                .saturating_add(1)
                .to_string(),
            "slide_group" => cue.map(|c| c.group.clone()).unwrap_or_default(),
            "slide_group_next" => lookup(1).map(|c| c.group.clone()).unwrap_or_default(),
            "slide_group_upcoming" => show
                .cues
                .iter()
                .skip(index + 1)
                .find(|c| !c.disabled && c.group != show.cues[index].group)
                .map(|c| c.group.clone())
                .unwrap_or_default(),
            "slide_group_color" => cue
                .map(|c| format!("#{:06x}", c.accent))
                .unwrap_or_default(),
            "slide_text_previous" => lookup(-1).map(|c| c.text.to_string()).unwrap_or_default(),
            "slide_text_next" => lookup(1).map(|c| c.text.to_string()).unwrap_or_default(),
            "slide_text" if offset != 0 => cue.map(|c| c.text.to_string()).unwrap_or_default(),
            "show_name_next" => self.neighbor[1].clone(),
            "show_name" => match offset {
                -1 => self.neighbor[0].clone(),
                1 => self.neighbor[1].clone(),
                0 => show.name().into(),
                _ => String::new(),
            },
            "project_section" => self.section.clone(),
            "project_item_number" => (self.project_index + 1).to_string(),
            "project_items_count" => self.count.to_string(),
            key if key.starts_with("meta_") => show.data["meta"]
                .as_object()
                .and_then(|m| m.iter().find(|(k, _)| normalized(k) == key[5..]))
                .map(|(_, v)| scalar(v))
                .unwrap_or_default(),
            key if key.starts_with('$') || key.starts_with("variable_") => {
                let name = key
                    .strip_prefix('$')
                    .or_else(|| key.strip_prefix("variable_"))?;
                self.metadata
                    .as_ref()
                    .and_then(|m| m["manifest"]["variables"].as_object())
                    .and_then(|map| {
                        map.values()
                            .find(|v| normalized(string(&v["name"])) == name)
                    })
                    .map(|v| {
                        scalar(if v["number"].is_number() {
                            &v["number"]
                        } else {
                            &v["text"]
                        })
                    })
                    .unwrap_or_default()
            }
            key if key.starts_with("time_") => {
                use chrono::{Duration, Months};
                let n = offset as i64;
                let (t, format) = match key {
                    "time_date" => (now + Duration::days(n), "%d"),
                    "time_str_day" => (now + Duration::days(n), "%A"),
                    "time_year" | "time_month" | "time_str_month" => {
                        let months = Months::new(
                            n.unsigned_abs() as u32 * if key == "time_year" { 12 } else { 1 },
                        );
                        let t = if n < 0 {
                            now.checked_sub_months(months)
                        } else {
                            now.checked_add_months(months)
                        }?;
                        (
                            t,
                            if key == "time_year" {
                                "%Y"
                            } else if key == "time_str_month" {
                                "%B"
                            } else {
                                "%m"
                            },
                        )
                    }
                    "time_hours" => (now + Duration::hours(n), "%H"),
                    "time_minutes" => (now + Duration::minutes(n), "%M"),
                    "time_seconds" => (now + Duration::seconds(n), "%S"),
                    _ => return None,
                };
                t.format(format).to_string()
            }
            key if key.starts_with("timer_") => {
                let planner = &desk?.planner;
                planner
                    .timer_choices()
                    .find(|(_, name)| normalized(name) == key[6..])
                    .and_then(|(id, _)| planner.stage_clock(Some(id)))
                    .map(|t| t.label)
                    .unwrap_or_default()
            }
            key if key.starts_with("video_") || key.starts_with("audio_") => {
                let d = desk?;
                let (kind, field) = key.split_once('_')?;
                let s = if kind == "video" {
                    d.decoder.as_ref().map(|v| v.0.status())
                } else {
                    d.player.0.as_ref().map(|v| v.status())
                };
                let ms = match field {
                    "time" => s.map(|v| v.position_ms),
                    "duration" => s.map(|v| v.duration_ms),
                    "countdown" => s.map(|v| v.duration_ms.saturating_sub(v.position_ms)),
                    _ => return None,
                };
                duration(ms.unwrap_or(0) / 1000)
            }
            _ => return None,
        };
        Some(if value.is_empty() {
            fallback.into()
        } else {
            value
        })
    }
    pub fn resolve(&self, index: usize, now: DateTime<Local>, desk: Option<&Desk>) -> Arc<Cue> {
        let original = &self.show.cues[index];
        let mut result = original.clone();
        for (i, l) in original.layers.iter().enumerate() {
            if !l.text.contains('{') {
                continue;
            }
            let mut edits = Vec::new();
            let mut start = None;
            let mut budget = 65_536usize;
            for (pos, ch) in l.text.char_indices() {
                if ch == '{' {
                    start = Some(pos);
                }
                if ch == '}'
                    && let Some(at) = start.take()
                    && pos - at <= 256
                    && let Some(value) = self.value(&l.text[at + 1..pos], index, now, desk)
                {
                    let Some(left) = budget.checked_sub(value.len()) else {
                        break;
                    };
                    budget = left;
                    edits.push((at..pos + 1, value));
                    if edits.len() >= 256 {
                        break;
                    }
                }
            }
            if edits.is_empty() {
                continue;
            }
            let layer = &mut Arc::make_mut(&mut Arc::make_mut(&mut result).layers)[i];
            (layer.text, layer.rich) = l.rich.substitute(&l.text, &edits);
        }
        if !Arc::ptr_eq(original, &result) {
            Arc::make_mut(&mut result).text = result
                .layers
                .iter()
                .filter(|l| l.editable && l.image.is_none())
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n")
                .into();
        }
        result
    }
}
impl Desk {
    pub fn refresh_values(&mut self, first: bool) -> bool {
        if first {
            self.screen.dynamic = Source::new(
                self.project(),
                self.selection.show,
                self.selection.cue,
                true,
            )
            .map(Arc::new);
        }
        let Some(source) = &self.screen.dynamic else {
            return false;
        };
        if !first && !source.ticking {
            return false;
        }
        let now = Local::now();
        let current = source.resolve(source.index, now, Some(self));
        let next = source.next.map(|i| source.resolve(i, now, Some(self)));
        self.screen.resolve(current, next);
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;
    use chrono::TimeZone;
    #[test]
    fn dynamic_text_uses_take_snapshot_and_handles_non_ascii() {
        let mut project = Project::empty();
        let mut show = Show::new(
            "Talk",
            &[
                (
                    "Intro",
                    "{show_name} {slide_number}/{layout_slides} {meta_author} {slide_group_next} {time_minutes+1} {$host} {meta_error?TBD} {literal}",
                ),
                ("Closing", "Thank you"),
            ],
        );
        show.data["meta"]["author"] = json!("Mélanie");
        project.shows[0] = Arc::new(show);
        project.interchange_data = Some(Arc::new(
            json!({"manifest":{"variables":{"h":{"name":"Host","text":"李"}}}}),
        ));
        let source = Source::new(&project, 0, 0, true).unwrap();
        let now = Local.with_ymd_and_hms(2026, 5, 5, 12, 59, 0).unwrap();
        Arc::make_mut(&mut project.shows[0]).data["name"] = json!("New name");
        let resolved = source.resolve(0, now, None);
        assert_eq!(
            resolved.text,
            "Talk 1/2 Mélanie Closing 00 李 TBD {literal}"
        );
        assert!(project.shows[0].cues[0].text.starts_with("{show_name}"));
        assert!(Arc::ptr_eq(
            &source.resolve(1, now, None),
            &source.show.cues[1]
        ));
    }
}
