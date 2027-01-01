//! Only an opaque approval ID can address a private preview. A controller
//! cannot enumerate windows, choose hardware, or provide a network address.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Camera,
    Monitor,
    Window,
    Ndi,
}
impl Source {
    fn action(self) -> &'static str {
        match self {
            Self::Camera => "start_camera",
            Self::Monitor | Self::Window => "start_screen",
            Self::Ndi => "show_live_source",
        }
    }
    pub(super) fn describe(self, id: &str, output: &str) -> Value {
        let mut request = json!({"action":self.action(),"id":id,"outputId":output});
        if self == Self::Ndi {
            request["type"] = json!("ndi");
        }
        request
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct SourceRequest {
    action: String,
    id: String,
    output: Option<String>,
}
fn opaque(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
}
impl SourceRequest {
    pub(crate) fn parse(v: &Value) -> Result<Self> {
        let fields = v.as_object().context("Expected one command")?;
        let action = v["action"].as_str().context("Missing source action")?;
        let id = v["id"]
            .as_str()
            .filter(|s| opaque(s))
            .context("Use the current preview permission ID")?;
        let output = v
            .get("outputId")
            .map(|v| {
                v.as_str()
                    .filter(|s| *s == "audience" || opaque(s))
                    .map(str::to_owned)
                    .context("Choose a reviewed audience output")
            })
            .transpose()?;
        let ndi = action == "show_live_source";
        ensure!(
            fields.keys().all(|key| match key.as_str() {
                "action" | "id" | "outputId" => true,
                "type" => ndi,
                "name" => !ndi,
                "groupId" => action == "start_camera",
                _ => false,
            }),
            "Unknown source field"
        );
        match action {
            // Upstream's omitted type selects OMT. Never reinterpret it as NDI.
            "show_live_source" => ensure!(v["type"] == "ndi", "Choose an approved NDI source"),
            "start_camera" | "start_screen" => {
                if let Some(label) = v.get("name") {
                    ensure!(
                        label.as_str().is_some_and(|s| s.len() <= 128
                            && !s
                                .chars()
                                .any(|c| c.is_control() || matches!(c, ':' | '/' | '\\'))),
                        "Invalid display label"
                    );
                }
                if let Some(group) = v.get("groupId") {
                    ensure!(group == "", "Camera groups cannot select a device");
                }
            }
            _ => anyhow::bail!("Unsupported source"),
        }
        Ok(Self {
            action: action.into(),
            id: id.into(),
            output,
        })
    }

    pub(super) fn matches(&self, source: Source, id: &str, output: &str) -> bool {
        self.action == source.action()
            && self.id == id
            && self.output.as_ref().is_none_or(|s| s == output)
    }
}

#[cfg(test)]
mod tests {
    use super::{Source, SourceRequest};
    use serde_json::json;
    #[test]
    fn permissions_do_not_reveal_capture_names_and_are_specific_to_input_and_destination() {
        let id = crate::show::id();
        let extra = crate::show::id();
        for source in [Source::Camera, Source::Monitor, Source::Window, Source::Ndi] {
            let mut descriptor = source.describe(&id, &extra);
            assert!(descriptor.get("name").is_none() && descriptor.get("device").is_none());
            let cmd = SourceRequest::parse(&descriptor).unwrap();
            assert!(cmd.matches(source, &id, &extra));
            assert!(!cmd.matches(source, &id, "audience"));
            assert!(!cmd.matches(source, &crate::show::id(), &extra));
            let other = if source == Source::Camera {
                Source::Monitor
            } else {
                Source::Camera
            };
            assert!(!cmd.matches(other, &id, &extra));
            descriptor.as_object_mut().unwrap().remove("outputId");
            let cmd = SourceRequest::parse(&descriptor).unwrap();
            assert!(cmd.matches(source, &id, &extra));
        }
    }

    #[test]
    fn raw_handles_addresses_stages_omt_and_implicit_devices_are_rejected() {
        let id = crate::show::id();
        for command in [
            json!({"action":"start_camera"}),
            json!({"action":"start_screen","id":"window:3:0"}),
            json!({"action":"start_screen","id":null}),
            json!({"action":"start_screen","id":"audience"}),
            json!({"action":"start_screen","id":id,"outputId":"stage"}),
            json!({"action":"start_screen","id":id,"outputId":""}),
            json!({"action":"start_screen","id":id,"outputId":null}),
            json!({"action":"start_camera","id":id,"groupId":"other"}),
            json!({"action":"start_camera","id":id,"name":"rtsp://untrusted"}),
            json!({"action":"start_camera","id":id,"name":"unsafe\nname"}),
            json!({"action":"start_camera","id":id,"deviceId":"real device"}),
            json!({"action":"show_live_source","id":"private sender","type":"ndi"}),
            json!({"action":"show_live_source","id":id,"type":"ndi","address":"untrusted"}),
            json!({"action":"show_live_source","id":id,"type":"omt"}),
            json!({"action":"show_live_source","id":id}),
        ] {
            assert!(SourceRequest::parse(&command).is_err(), "{command}");
        }
        let camera = json!({"action":"start_camera","id":id,"groupId":"","name":"Review"});
        assert!(
            SourceRequest::parse(&camera)
                .unwrap()
                .matches(Source::Camera, &id, "audience")
        );
    }
}
