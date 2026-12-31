//! Read-only feedback. Build bounded projections here instead of forwarding
//! entire user documents (which may contain file paths or private settings).
use super::command::{lookup, project_id, text};
use super::*;

const LIMIT: usize = 512;
fn clipped(s: &str, limit: usize) -> &str {
    &s[..s.floor_char_boundary(limit.min(s.len()))]
}
fn label(s: &str) -> &str {
    clipped(s, 256)
}
fn slide_projection(show: &Show, c: &Cue) -> V {
    let global = label(string(&show.data["slides"][&c.id]["globalGroup"]));
    json!({"group":label(&c.group),"globalGroup":global,"items":[{"type":"text","lines":[{"text":[{"value":clipped(&c.text,8192)}]}]}]})
}
fn reference(c: &Cue, index: usize) -> V {
    json!({"id":label(&c.id),"layoutIndex":c.index,"index":index,
        "type":if c.child{"child"}else{"parent"},"data":{"disabled":c.disabled}})
}
pub(super) fn library(action: &str, data: &V, p: &Project, selected: usize) -> Result<V> {
    if matches!(action, "get_projects" | "get_project" | "get_shows") {
        ensure!(
            p.shows.len() <= LIMIT,
            "Project too large for this API response"
        );
        let id = label(project_id(p));
        if action == "get_shows" {
            let mut result = json!({});
            for show in &p.shows {
                result[label(&show.key)] = json!({"name":label(show.name()),"category":label(string(&show.data["category"]))});
            }
            return Ok(result);
        }
        if let Some(key) = data.get("id") {
            ensure!(key == id || key == "active", "Project unavailable");
        }
        let shows = p
            .shows
            .iter()
            .map(|s| json!({"id":label(&s.key),"name":label(s.name()),"type":"show"}))
            .collect::<Vec<_>>();
        let project = json!({"name":label(&p.name),"shows":shows});
        return Ok(if action == "get_project" {
            project
        } else {
            json!({(id):project})
        });
    }
    let key = if action == "get_slide" {
        "showId"
    } else {
        "id"
    };
    let show = lookup(
        p,
        selected,
        data.get(key).map(|_| text(data, key)).transpose()?,
    )?;
    let id = label(&show.key);
    let layout = label(show.layout());
    if action == "get_slide" {
        let cue = if data.get("slideId").is_some() {
            let sid = text(data, "slideId")?;
            show.cues.iter().find(|c| c.id == sid)
        } else {
            show.cues.first()
        };
        return Ok(cue.map(|c| slide_projection(show, c)).unwrap_or(V::Null));
    }
    ensure!(
        show.cues.len() <= LIMIT,
        "Layout too large for this API response"
    );
    if action == "get_show_layout" {
        return Ok(V::Array(
            show.cues
                .iter()
                .enumerate()
                .map(|(i, c)| reference(c, i))
                .collect(),
        ));
    }
    if action == "get_groups" {
        let groups = show
            .cues
            .iter()
            .filter(|c| !c.child)
            .map(|c| json!({"id":label(&c.id),"group":label(&c.group),"globalGroup":label(string(&show.data["slides"][&c.id]["globalGroup"]))}))
            .collect::<Vec<_>>();
        return Ok(json!({"id":id,"value":groups}));
    }
    ensure!(
        show.cues.iter().map(|c| c.text.len()).sum::<usize>() <= 131072,
        "Show text too large"
    );
    if action == "get_plain_text" {
        let value = show
            .cues
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        return Ok(json!({"id":id,"value":value}));
    }
    ensure!(action == "get_show", "Unsupported query");
    let mut slides = json!({});
    let mut order: Vec<V> = vec![];
    let mut children = vec![];
    for c in &show.cues {
        slides[label(&c.id)] = slide_projection(show, c);
        if c.child {
            children.push(label(&c.id));
            if let Some(parent) = order.last_mut() {
                parent["children"][label(&c.id)] = json!({"disabled":c.disabled});
            }
        } else {
            if let Some(previous) = order.last() {
                slides[string(&previous["id"])]["children"] = json!(children);
            }
            children.clear();
            order.push(json!({"id":label(&c.id),"disabled":c.disabled}));
        }
    }
    if let Some(parent) = order.last() {
        slides[string(&parent["id"])]["children"] = json!(children);
    }
    Ok(
        json!({"name":label(show.name()),"settings":{"activeLayout":layout},
        "layouts":{(layout):{"name":label(string(&show.data["layouts"][show.layout()]["name"])),"slides":order}},"slides":slides}),
    )
}

impl Desk {
    fn variable(&self, key: &str) -> V {
        let c = self
            .screen
            .current
            .as_ref()
            .filter(|_| !self.screen.hide_text);
        let position = self.screen.position.as_ref();
        let live = position.and_then(|(id, _)| self.project().shows.iter().find(|s| s.key == *id));
        let value = match key {
            "show_name" => label(live.map_or(self.show().name(), |s| s.name())).to_owned(),
            "project_name" => label(&self.project().name).to_owned(),
            "layout_slides" => live
                .map_or(self.show(), AsRef::as_ref)
                .cues
                .len()
                .to_string(),
            "slide_number" => position
                .map(|(_, i)| (i + 1).to_string())
                .unwrap_or_default(),
            "slide_text" => c
                .map(|c| clipped(&c.text, 4096).to_owned())
                .unwrap_or_default(),
            "slide_text_next" => self
                .screen
                .next
                .as_ref()
                .map(|c| clipped(&c.text, 4096).to_owned())
                .unwrap_or_default(),
            "slide_group" => c.map(|c| label(&c.group).to_owned()).unwrap_or_default(),
            "slide_group_next" => self
                .screen
                .next
                .as_ref()
                .map(|c| label(&c.group).to_owned())
                .unwrap_or_default(),
            "project_items_count" => self.project().shows.len().to_string(),
            "project_item_number" => (self.selection.show + 1).to_string(),
            "timer" => self.screen.clock(),
            _ => String::new(),
        };
        V::String(value)
    }
    pub(super) fn api_variables(&self, data: &V) -> Result<V> {
        let mut values = json!({});
        if let Some(keys) = data["keys"].as_array() {
            ensure!(keys.len() <= 32, "Too many keys");
            for key in keys {
                let key = key
                    .as_str()
                    .filter(|v| v.len() <= 64)
                    .ok_or_else(|| anyhow::anyhow!("Invalid variable"))?;
                values[key] = self.variable(key.trim_matches(['{', '}']));
            }
        }
        Ok(json!({"isVariable":true,"values":values}))
    }
    fn cleared(&self) -> V {
        let s = &self.screen;
        let slide = s.current.is_none() || s.hide_text;
        let background = s.hide_bg
            || (s.motion.is_none()
                && !s
                    .current
                    .as_ref()
                    .is_some_and(|cue| cue.image.is_some() || cue.motion.is_some()));
        let overlays = s.overlay.is_empty() && s.overlay_layers.empty();
        let audio = self.player.0.is_none() && !self.player.1.running();
        let timers = s.advance.is_none() && !self.advance_on_end;
        json!({"all":slide && background && overlays && audio && timers && s.strokes.is_empty(),
            "slide":slide,"background":background,"overlays":overlays,"audio":audio,"slideTimers":timers})
    }
    fn output(&self) -> V {
        let slide = self
            .screen
            .position
            .as_ref()
            .filter(|_| !self.screen.hide_text)
            .map(|(id, i)| {
                let layout = self
                    .project()
                    .shows
                    .iter()
                    .find(|s| s.key == *id)
                    .map(|s| label(s.layout()));
                json!({"id":label(id),"index":i,"layout":layout})
            });
        let background = (self.cleared()["background"] == false).then(|| json!({"active":true}));
        json!({"slide":slide,"background":background,"locked":self.locked,
            "overlays":if self.screen.overlay.is_empty(){vec![]}else{vec![label(&self.screen.overlay)]}})
    }
    pub(super) fn query_api(&self, action: &str, data: &V) -> Result<V> {
        let video = self
            .decoder
            .as_ref()
            .map(|v| v.0.status())
            .unwrap_or_default();
        let audio = self
            .player
            .0
            .as_ref()
            .map(|p| p.status())
            .unwrap_or_default();
        let status = if action.starts_with("get_playing_video") {
            video
        } else {
            audio
        };
        let duration = status.duration_ms as f64 / 1000.;
        let time = status.position_ms as f64 / 1000.;
        Ok(match action {
            "get_output" => self.output(),
            "get_cleared" => self.cleared(),
            "get_output_slide_text" => self.variable("slide_text"),
            "get_output_group_name" => self.variable("slide_group"),
            "get_state" => {
                json!({"output":self.output(),"cleared":self.cleared(),"locked":self.locked,
                "showId":label(&self.show().key),"index":self.selection.cue,"editing":self.page=="Edit",
                "current":self.variable("slide_text"),"next":self.variable("slide_text_next"),"timer":self.screen.clock()})
            }
            "get_playing_video_duration" | "get_playing_audio_duration" => json!(duration),
            "get_playing_video_time" | "get_playing_audio_time" => json!(time),
            "get_playing_video_time_left" | "get_playing_audio_time_left" => {
                json!((duration - time).max(0.))
            }
            "get_media_loop_state" => json!(video.repeat),
            "get_playing_video_state" => {
                json!({"duration":duration,"time":time,"paused":video.paused,"loop":video.repeat,"muted":video.muted})
            }
            "get_playing_audio_data" => {
                if self.player.0.is_some() {
                    json!({"id":"main","name":"Main","paused":audio.paused,"isMic":false,"duration":duration})
                } else {
                    V::Null
                }
            }
            "get_timers" => V::Array(
                self.planner
                    .timer_choices()
                    .take(128)
                    .map(|(id, name)| {
                        let live = self.planner.stage_clock(Some(id));
                        json!({"id":label(id),"name":label(name),"time":live.map(|t|t.label)})
                    })
                    .collect(),
            ),
            "get_dynamic_value" => self.variable(text(data, "value")?.trim_matches(['{', '}'])),
            "get_shows" | "get_show" | "get_show_layout" | "get_slide" | "get_project"
            | "get_projects" | "get_groups" | "get_plain_text" => {
                library(action, data, self.project(), self.selection.show)?
            }
            _ => anyhow::bail!("Unsupported API query"),
        })
    }
}
