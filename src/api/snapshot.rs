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
fn reference(show: &Show, c: &Cue, index: usize) -> V {
    json!({"id":label(&c.id),"layoutIndex":c.index,"index":index,
        "type":if c.child{"child"}else{"parent"},"data":timing(show,c)})
}
// Expose only compiled timing and flags, never the raw layout entry. It can
// contain local file names, notes, action arguments and private device IDs.
fn timing(show: &Show, c: &Cue) -> V {
    json!({"disabled":c.disabled,"nextTimer":c.delay,"end":show.options(c)["end"]==true})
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
            .map(|s| json!({"id":label(&s.key),"name":label(s.name()),"type":"show","played":crate::context_menu::played(p,s)}))
            .collect::<Vec<_>>();
        let project = json!({"name":label(&p.name),"shows":shows});
        return Ok(if action == "get_project" {
            project
        } else {
            json!({(id):project})
        });
    }
    if matches!(
        action,
        "get_categories" | "get_actions" | "get_variable" | "get_variables"
    ) {
        return catalog(action, data, p);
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
        } else if data.get("index").is_some() {
            show.cues.get(super::command::index(data)?)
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
                .map(|(i, c)| reference(show, c, i))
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
        let value = crate::quickedit::api::render(show)?;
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
                parent["children"][label(&c.id)] = timing(show, c);
            }
        } else {
            if let Some(previous) = order.last() {
                slides[string(&previous["id"])]["children"] = json!(children);
            }
            children.clear();
            let mut row = timing(show, c);
            row["id"] = json!(label(&c.id));
            order.push(row);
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

fn catalog(action: &str, data: &V, p: &Project) -> Result<V> {
    let key = match action {
        "get_categories" => "categories",
        "get_actions" => "actions",
        _ => "variables",
    };
    let doc = p.interchange_data.as_deref().unwrap_or(&V::Null);
    let mut rows = Vec::new();
    let mut categories = json!({});
    if action == "get_variable" {
        ensure!(
            data.get("id").is_some() || data.get("name").is_some(),
            "Choose a variable"
        );
        if data.get("id").is_some() {
            text(data, "id")?;
        }
        if data.get("name").is_some() {
            text(data, "name")?;
        }
    }
    for (id, item) in doc["manifest"][key]
        .as_object()
        .into_iter()
        .flatten()
        .take(512)
    {
        if id.len() > 128 || id.contains(['/', '\\']) || !item.is_object() {
            continue;
        }
        let name = label(string(&item["name"]));
        if key == "categories" {
            categories[id] = json!({"name":name});
            continue;
        }
        if key == "actions" {
            rows.push(json!({"id":id,"name":name}));
            continue;
        }
        if action == "get_variable"
            && data["id"] != id.as_str()
            && (data.get("id").is_some() || data["name"] != name)
        {
            continue;
        }
        let body = clipped(string(&item["text"]), 512);
        let val = if item["number"].is_number() {
            item["number"].clone()
        } else {
            json!(body)
        };
        let kind = item["type"].as_str().map(label).unwrap_or("number");
        let row = json!({"id":id,"name":name,"type":kind,"value":val,"text":body,"enabled":item["enabled"]!=false});
        if action == "get_variable" {
            if data["id"] == id.as_str() || (data.get("id").is_none() && data["name"] == name) {
                return Ok(row);
            }
        } else {
            rows.push(row);
        }
    }
    if key == "categories" {
        return Ok(categories);
    }
    if action == "get_variable" {
        return Ok(V::Null);
    }
    if key == "actions" {
        rows.sort_by_cached_key(|v| string(&v["name"]).to_lowercase());
    }
    Ok(V::Array(rows))
}
fn cue_data(show: &Show, c: &Cue, index: usize) -> V {
    json!({"showId":label(&show.key),"layoutId":label(show.layout()),"slideId":label(&c.id),
        "index":index,"number":index+1,"group":label(&c.group),"child":c.child,"disabled":c.disabled,
        "text":clipped(&c.text,8192)})
}

/// Expand known display variables only. Never call the presenter’s full
/// resolver, which may include private notes or desktop-specific fields.
pub(super) fn dynamic(template: &str, mut value: impl FnMut(&str) -> V) -> Result<V> {
    if !template.contains('{') {
        let resolved = value(template);
        return Ok(if resolved.is_null() {
            json!(template)
        } else {
            resolved
        });
    }
    let mut rest = template;
    let mut result = String::new();
    let mut tokens = 0;
    while let Some((prefix, tail)) = rest.split_once('{') {
        let Some((token, next)) = tail.split_once('}') else {
            break;
        };
        tokens += 1;
        ensure!(tokens <= 16, "Too many variables");
        result.push_str(prefix);
        if let Some(v) = value(token).as_str() {
            result.push_str(v);
        } else {
            result.push('{');
            result.push_str(token);
            result.push('}');
        }
        ensure!(result.len() <= 8192, "Dynamic text too long");
        rest = next;
    }
    result.push_str(rest);
    ensure!(result.len() <= 8192, "Dynamic text too long");
    Ok(V::String(result))
}
impl Desk {
    fn cue_feedback(&self, next: bool) -> V {
        let Some((id, index)) = self.screen.position.as_ref() else {
            return V::Null;
        };
        let Some(show) = self.project().shows.iter().find(|s| &s.key == id) else {
            return V::Null;
        };
        let cue = if next {
            self.screen.next.as_deref()
        } else {
            self.screen.current.as_deref()
        };
        let Some(cue) = cue else {
            return V::Null;
        };
        let i = if next {
            let Some((i, _)) = show
                .cues
                .iter()
                .enumerate()
                .skip(index.saturating_add(1))
                .find(|(_, c)| !c.disabled && c.id == cue.id)
            else {
                return V::Null;
            };
            i
        } else {
            *index
        };
        let mut data = cue_data(show, cue, i);
        data["hidden"] = json!(!next && self.screen.hide_text);
        data
    }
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
            "show_name_next" => self
                .project()
                .shows
                .get(self.selection.show + 1)
                .map(|s| label(s.name()).to_owned())
                .unwrap_or_default(),
            "slide_id" => c.map(|c| label(&c.id).to_owned()).unwrap_or_default(),
            "show_id" => live.map(|s| label(&s.key).to_owned()).unwrap_or_default(),
            "project_name" | "active_project_name" => label(&self.project().name).to_owned(),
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
            "log_song_usage" => self.usage.enabled().to_string(),
            "project_items_count" => self.project().shows.len().to_string(),
            "project_item_number" => (self.selection.show + 1).to_string(),
            "timer" => self.screen.clock(),
            _ if key.starts_with('$') || key.starts_with("variable_") => {
                let name = key
                    .strip_prefix('$')
                    .or_else(|| key.strip_prefix("variable_"))
                    .unwrap_or_default();
                let Ok(row) = catalog("get_variable", &json!({"name":name}), self.project()) else {
                    return V::Null;
                };
                if row.is_null() || row["enabled"] == false {
                    return V::Null;
                }
                if let Some(text) = row["value"].as_str() {
                    text.to_string()
                } else {
                    row["value"].to_string()
                }
            }
            _ => return V::Null,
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
                let value = self.variable(key.trim_matches(['{', '}']));
                values[key] = if value.is_null() { json!("") } else { value };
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
                json!({"id":label(id),"index":i,"layout":layout,"slideId":self.screen.current.as_ref().map(|c|label(&c.id))})
            });
        let background = (self.cleared()["background"] == false).then(|| json!({"active":true}));
        json!({"slide":slide,"background":background,"locked":self.locked,
            "overlays":self.screen.overlay_layers.api_ids().take(128).map(label).collect::<Vec<_>>()})
    }
    pub(super) fn query_api(&self, action: &str, data: &V) -> Result<V> {
        let video = self
            .decoder
            .as_ref()
            .map(|v| v.0.status())
            .unwrap_or_default();
        let channel = if action.starts_with("get_playing_audio") {
            self.api_audio_channel(
                data.get("channelId")
                    .map(|_| text(data, "channelId"))
                    .transpose()?,
            )?
        } else {
            None
        };
        let audio_state = self.api_audio_status(channel);
        let audio = audio_state.unwrap_or_default();
        let status = if action.starts_with("get_playing_video") {
            video
        } else {
            audio
        };
        let duration = status.duration_ms as f64 / 1000.;
        let time = status.position_ms as f64 / 1000.;
        Ok(match action {
            "get_output" => self.output(),
            "get_outputs" => self.api_outputs(),
            "get_output_styles" => crate::styles::api_styles()?,
            "get_actions" => {
                self.api_action_flags(library(action, data, self.project(), self.selection.show)?)
            }
            "get_content_provider_sync" => self.provider_status(),
            "get_stage_layouts" => self.peer_layout_flags(self.api_stage_layouts()),
            "get_live_cue" => self.cue_feedback(false),
            "get_next_cue" => self.cue_feedback(true),
            "get_selected_cue" => cue_data(self.show(), self.cue(), self.selection.cue),
            "get_overlays" => {
                let mut overlays=self.project().overlays.iter().take(512).map(|card|{
                    let active=self.screen.overlay_layers.api_ids().any(|v|v==card.api_id());
                    json!({"id":label(card.api_id()),"name":label(card.name()),"active":active,"locked":card.api_locked()})
                }).collect::<Vec<_>>();
                overlays.sort_by_cached_key(|v| string(&v["name"]).to_lowercase());
                V::Array(overlays)
            }
            "get_cleared" => self.cleared(),
            "get_output_slide_text" => self.variable("slide_text"),
            "get_output_group_name" => self.variable("slide_group"),
            "get_chat_messages" => {
                ensure!(
                    !self.locked && self.page != "Edit" && self.api.server.is_some(),
                    "Operator chat unavailable"
                );
                self.api.chat.history()?
            }
            "get_state" => {
                json!({"output":self.output(),"cleared":self.cleared(),"locked":self.locked,"revision":self.writer.revision(),
                "showId":label(&self.show().key),"index":self.selection.cue,"editing":self.page=="Edit",
                "live":self.cue_feedback(false),"nextCue":self.cue_feedback(true),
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
            "get_playing_audio_data" | "get_playing_audio_state" => {
                if audio_state.is_none() {
                    V::Null
                } else {
                    let (id, name) = match channel {
                        Some(0) => ("deck_a", "Playlist A"),
                        Some(1) => ("deck_b", "Playlist B"),
                        _ => ("main", "Main"),
                    };
                    json!({"id":id,"name":name,"paused":audio.paused,"isMic":false,"duration":duration,"time":time,
                        "volume":audio.volume as f64/100.,"loop":audio.repeat,"muted":audio.muted})
                }
            }
            "get_templates" => self.templates.api_templates()?,
            "get_audio_streams" => self.stream_permissions(),
            "get_live_source_permissions" => self.source_permissions(),
            "get_obs_permissions" => self.api_obs_permissions(),
            "get_playback_items" => self.api_playback_items(),
            "get_playlists" => self.api_playlists(),
            "get_playlist" => {
                self.api_playlist(data.get("id").map(|_| text(data, "id")).transpose()?)
            }
            "get_timers" => self.planner.api_timers(),
            "get_dynamic_value" => dynamic(text(data, "value")?, |key| self.variable(key))?,
            "get_shows" | "get_show" | "get_show_layout" | "get_slide" | "get_project"
            | "get_projects" | "get_groups" | "get_plain_text" | "get_categories"
            | "get_variables" | "get_variable" => {
                library(action, data, self.project(), self.selection.show)?
            }
            _ => anyhow::bail!("Unsupported API query"),
        })
    }
}
