//! Controls for live tools. Validate the entire request before starting a clock
//! or advancing a question. These commands never open a network or audio device.
use super::command::{lookup, text};
use crate::{Desk, Project, Result, Show, V, ensure};
use anyhow::Context as _;
use std::collections::BTreeSet;

#[derive(Debug, PartialEq)]
pub(super) enum Live {
    Effect(String),
    Metronome {
        tempo: Option<u16>,
        beats: Option<u8>,
        metadata: bool,
    },
    Timers {
        show: Option<String>,
        slide: Option<String>,
        overlays: Vec<String>,
    },
    Interaction(crate::interaction::Transport),
}
fn whole(v: &V, field: &str, max: u64) -> Result<Option<u64>> {
    v.get(field)
        .map(|n| {
            n.as_u64()
                .filter(|n| (1..=max).contains(n))
                .with_context(|| format!("Invalid {field}"))
        })
        .transpose()
}
impl Live {
    pub(super) fn parse(v: &V) -> Result<Self> {
        let fields = |allowed: &[&str]| {
            v.as_object().is_some_and(|m| {
                m.keys()
                    .all(|k| k == "action" || allowed.contains(&k.as_str()))
            })
        };
        match text(v, "action")? {
            "id_start_effect" => {
                ensure!(fields(&["id"]), "Only a local effect ID is supported");
                Ok(Self::Effect(text(v, "id")?.to_owned()))
            }
            "start_metronome" => {
                ensure!(
                    fields(&["tempo", "beats", "metadataBPM"]),
                    "Unknown metronome setting"
                );
                Ok(Self::Metronome {
                    tempo: whole(v, "tempo", 320)?.map(|n| n as u16),
                    beats: whole(v, "beats", 16)?.map(|n| n as u8),
                    metadata: v
                        .get("metadataBPM")
                        .map(|n| n.as_bool().context("Invalid metadata flag"))
                        .transpose()?
                        .unwrap_or(false),
                })
            }
            "start_slide_timers" => {
                ensure!(
                    fields(&["showId", "slideId", "overlayIds"]),
                    "Unknown timer setting"
                );
                let optional =
                    |k: &str| v.get(k).map(|_| text(v, k).map(str::to_owned)).transpose();
                let show = optional("showId")?;
                let slide = if v["slideId"] == "" {
                    None
                } else {
                    optional("slideId")?
                };
                ensure!(
                    slide.is_some() || show.as_deref().is_none_or(|s| s == "active"),
                    "Specify slideId when targeting another show"
                );
                let mut overlays = vec![];
                if let Some(ids) = v.get("overlayIds") {
                    let ids = ids.as_array().context("Expected overlay IDs")?;
                    ensure!(ids.len() <= 64, "Too many overlays");
                    for id in ids {
                        overlays.push(
                            id.as_str()
                                .filter(|s| {
                                    !s.trim().is_empty()
                                        && s.len() <= 256
                                        && !s.chars().any(char::is_control)
                                })
                                .context("Invalid overlay ID")?
                                .to_owned(),
                        );
                    }
                }
                Ok(Self::Timers {
                    show,
                    slide,
                    overlays,
                })
            }
            _ => Ok(Self::Interaction(crate::interaction::Transport::parse(v)?)),
        }
    }
}

fn counters<'a>(
    project: &'a Project,
    show: &'a Show,
    slide: &str,
    overlays: &[String],
) -> Result<Vec<String>> {
    let slide = show.data["slides"].get(slide).context("No such slide")?;
    let mut ids = BTreeSet::new();
    for doc in std::iter::once(Ok(slide)).chain(overlays.iter().map(|key| {
        project
            .overlays
            .iter()
            .find(|o| o.api_id() == key)
            .map(|o| &o.history_document()["overlay"])
            .context("Overlay missing")
    })) {
        for item in doc?["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| v["type"] == "timer")
        {
            if let Some(id) = item["timer"]["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| item["timerId"].as_str())
                .filter(|s| !s.is_empty())
            {
                ensure!(
                    id.len() <= 256 && !id.chars().any(char::is_control),
                    "Invalid timer reference"
                );
                ids.insert(id.to_owned());
                ensure!(ids.len() <= 256, "Too many timers");
            }
        }
    }
    ensure!(!ids.is_empty(), "No linked timers");
    Ok(ids.into_iter().collect())
}

impl Desk {
    pub(super) fn api_live(&mut self, live: Live) -> Result<()> {
        match live {
            Live::Effect(key) => self.api_effect(&key),
            Live::Interaction(command) => self.api_interaction(command),
            Live::Metronome {
                tempo,
                beats,
                metadata,
            } => self.api_metronome(tempo, beats, metadata),
            Live::Timers {
                show,
                slide,
                overlays,
            } => {
                let (show, slide) = if let Some(slide) = slide {
                    (
                        lookup(self.project(), self.selection.show, show.as_deref())?,
                        slide,
                    )
                } else {
                    let (key, _) = self.screen.position.as_ref().context("No live slide")?;
                    let id = self
                        .screen
                        .current
                        .as_ref()
                        .context("No live slide")?
                        .id
                        .clone();
                    let show = self
                        .project()
                        .shows
                        .iter()
                        .find(|s| &s.key == key)
                        .context("Live show missing")?;
                    (show.as_ref(), id)
                };
                let ids = counters(self.project(), show, &slide, &overlays)?;
                self.planner.start_references(&mut self.screen, &ids)
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;
    #[test]
    fn metronome_ranges_and_malformed_interaction_requests() {
        assert_eq!(
            Live::parse(&json!({"action":"start_metronome","tempo":106,"beats":7})).unwrap(),
            Live::Metronome {
                tempo: Some(106),
                beats: Some(7),
                metadata: false
            }
        );
        for bad in [
            json!({"action":"start_metronome","tempo":0}),
            json!({"action":"start_metronome","beats":17}),
            json!({"action":"start_metronome","tempo":1.1}),
            json!({"action":"start_metronome","metadataBPM":1}),
            json!({"action":"start_metronome","audio":true}),
            json!({"action":"interaction_previous","id":1}),
            json!({"action":"interaction_start","id":"x","invite":true}),
            json!({"action":"interaction_stop","id":""}),
            json!({"action":"start_slide_timers","overlayIds":true}),
            json!({"action":"start_slide_timers","showId":"other"}),
        ] {
            assert!(Live::parse(&bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn timers_follow_selected_doc_and_only_explicit_overlays() {
        let mut p = Project::empty();
        let mut s = Show::new("Test", &[("First", "A"), ("Last", "B")]);
        let id = s.cues[1].id.clone();
        s.data["slides"][&id]["items"] = json!([
            {"type":"timer","timerId":"a"},{"type":"timer","timer":{"id":"a"}},
            {"type":"timer","timer":{"id":"b"}},{"type":"text","timerId":"secret"}
        ]);
        p.overlays.push(serde_json::from_value(json!({"key":"counter","document":{"name":"Counter","items":[{"type":"timer","timerId":"c","style":"width:200px;height:100px"}]}})).unwrap());
        assert_eq!(counters(&p, &s, &id, &[]).unwrap(), ["a", "b"]);
        assert_eq!(
            counters(&p, &s, &id, &["counter".into()]).unwrap(),
            ["a", "b", "c"]
        );
        assert!(counters(&p, &s, &id, &["unknown".into()]).is_err());
        assert!(counters(&p, &s, &s.cues[0].id, &[]).is_err());
    }
}
