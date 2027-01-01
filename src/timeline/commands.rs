//! Compile only known in-app actions. Timed waits are offsets in the event
//! list, so pausing, seeking, looping and stopping never leave delayed jobs.
use super::{
    Desk, Project, V, json,
    sequence::{COMMANDS, MAX, Operation, Plan},
    string,
};
use anyhow::{Context, Result, ensure};

pub(super) fn duration(value: &V) -> Result<u64> {
    let seconds = value
        .as_f64()
        .filter(|n| (0.0..=86_400.).contains(n))
        .context("Invalid duration in seconds")?;
    Ok((seconds * 1000.).round() as u64)
}

fn text<'a>(data: &'a V, key: &str) -> Result<&'a str> {
    data[key]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 1024)
        .context("Missing timer or overlay reference")
}

fn overlay(p: &Project, name: &str, data: &V) -> Result<V> {
    let target = match name {
        "index_select_overlay" => {
            let n = usize::try_from(data["index"].as_u64().context("Missing overlay number")?)?;
            ensure!(
                p.overlays.len() <= 512,
                "Use the overlay ID for large collections"
            );
            let mut order = p.overlays.iter().collect::<Vec<_>>();
            order.sort_by_cached_key(|card| {
                let s = card.name();
                s[..s.floor_char_boundary(256.min(s.len()))].to_lowercase()
            });
            order.get(n).copied()
        }
        "name_select_overlay" => {
            let value = text(data, "value")?;
            p.overlays
                .iter()
                .find(|card| card.name().eq_ignore_ascii_case(value))
        }
        _ => {
            let key = text(data, "id")?;
            p.overlays.iter().find(|card| card.api_id() == key)
        }
    }
    .context("Overlay unavailable")?;
    let desired = match name {
        "clear_overlay" => Some(false),
        "name_select_overlay" => None,
        _ => data
            .get("value")
            .map(|v| {
                v.as_bool()
                    .context("Use true or false to control the overlay")
            })
            .transpose()?,
    };
    Ok(json!({"id":target.api_id(),"value":desired}))
}

impl Plan {
    pub(super) fn commands(&mut self, p: &Project, mut time: u64, data: &V) -> Result<()> {
        for key in ["conditions", "actionValues"] {
            ensure!(
                data[key].is_null() || data[key].is_object(),
                "Malformed timeline action"
            );
        }
        let triggers = data["triggers"]
            .as_array()
            .context("No triggers on action")?;
        ensure!(
            !triggers.is_empty() && triggers.len() <= 64,
            "Choose between 1 and 64 triggers"
        );
        for entry in triggers {
            let id = string(entry);
            ensure!(
                !id.is_empty() && id.len() <= 256,
                "Invalid trigger identifier"
            );
            let name = id.split(':').next().unwrap_or_default();
            ensure!(
                data["conditions"][id].is_null(),
                "Conditional timeline actions require review"
            );
            let args = &data["actionValues"][id];
            ensure!(
                args.is_null() || args.is_object(),
                "Invalid timeline arguments"
            );
            ensure!(
                args["outputId"].is_null() && args["outputIds"].is_null(),
                "Targeted output actions are unsupported"
            );
            if name == "wait" {
                time += duration(&args["number"])?;
                ensure!(time <= MAX, "Wait exceeds one day");
                self.end = self.end.max(time);
                continue;
            }
            ensure!(
                COMMANDS.contains(&name),
                "Unsupported timeline command {name}"
            );
            let payload = match name {
                "index_select_overlay"
                | "name_select_overlay"
                | "id_select_overlay"
                | "clear_overlay" => overlay(p, name, args)?,
                "id_start_timer" | "id_stop_timer" | "id_pause_timer" => {
                    json!({"id":text(args,"id")?})
                }
                "name_start_timer" | "name_stop_timer" | "name_pause_timer" => {
                    json!({"value":text(args,"value")?})
                }
                _ => V::Null,
            };
            self.push(time, Operation::Command(name.into(), payload), 0)?;
        }
        Ok(())
    }
}

impl Desk {
    pub(super) fn timeline_overlay(&mut self, data: &V) -> Result<()> {
        let key = text(data, "id")?;
        let i = self
            .project()
            .overlays
            .iter()
            .position(|o| o.api_id() == key)
            .context("Overlay unavailable")?;
        let active = self.screen.overlay_layers.api_ids().any(|s| s == key);
        if data["value"].as_bool() != Some(active) {
            ensure!(
                !active || !self.project().overlays[i].api_locked(),
                "Overlay is locked"
            );
            self.toggle_overlay(i)?;
        }
        Ok(())
    }
    pub(super) fn timeline_action(&self, row: &mut V, action: &str, n: usize) -> Result<()> {
        ensure!(COMMANDS.contains(&action), "Unknown action");
        row["type"] = json!("action");
        row["data"] = json!({"triggers":[action],"actionValues":{}});
        match action {
            "id_start_timer" | "id_stop_timer" | "id_pause_timer" => {
                let (key, name) = self
                    .planner
                    .timer_choices()
                    .nth(n)
                    .context("Choose a timer number")?;
                row["name"] = json!(format!("{action} · {name}"));
                row["data"]["actionValues"][action] = json!({"id":key});
            }
            "id_select_overlay" | "clear_overlay" => {
                let card = self
                    .project()
                    .overlays
                    .get(n)
                    .context("Choose an overlay number")?;
                row["name"] = json!(format!("{action} · {}", card.name()));
                let mut args = json!({"id":card.api_id()});
                if action == "id_select_overlay" {
                    args["value"] = json!(true);
                }
                row["data"]["actionValues"][action] = args;
            }
            _ => {}
        }
        Ok(())
    }
}
