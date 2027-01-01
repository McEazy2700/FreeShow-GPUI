use anyhow::{Context, Result, ensure};
use serde_json::Value as V;
use std::{
    fmt,
    time::{Duration, Instant},
};

#[derive(PartialEq, Clone)]
pub(in crate::api) struct Signal {
    pub id: String,
    pub url: String,
    pub method: String,
    pub mime: String,
    pub body: String,
}
#[derive(PartialEq)]
pub(in crate::api) enum Request {
    Rest(Signal),
    Emit(String, Option<V>),
}
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HTTP action")
    }
}
fn clean(text: &str, max: usize) -> bool {
    text.len() <= max
        && text.chars().all(|c| {
            !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
}
fn label(s: &str) -> Result<String> {
    ensure!(
        !s.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
        "Choose a short emitter ID using letters, numbers, - or _"
    );
    Ok(s.to_owned())
}
impl Signal {
    pub(super) fn new(
        id: &str,
        target: &str,
        method: &str,
        mime: &str,
        body: &str,
    ) -> Result<Self> {
        ensure!(
            target.is_ascii()
                && clean(target, 512)
                && !target.contains([' ', char::from(92), '@', '#', '?']),
            "Use an address without credentials, query parameters or fragments"
        );
        let url = url::Url::parse(target).context("Enter the full HTTP or HTTPS address")?;
        ensure!(
            url.host().is_some()
                && url.port() != Some(0)
                && url.username().is_empty()
                && url.password().is_none()
                && matches!(url.scheme(), "http" | "https"),
            "Invalid web address"
        );
        if url.scheme() == "http" {
            let local = match url.host() {
                Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private(),
                Some(url::Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unique_local(),
                _ => false,
            };
            ensure!(
                local,
                "Use a private or loopback IP for plain HTTP, or choose HTTPS"
            );
        }
        let method = match method {
            "" => "GET",
            "GET" | "POST" | "PUT" => method,
            _ => anyhow::bail!("Choose GET, POST or PUT"),
        };
        ensure!(
            matches!(
                mime,
                "" | "application/json" | "text/plain" | "application/x-www-form-urlencoded"
            ),
            "Unsupported content type"
        );
        ensure!(
            clean(body, 2048) && (method != "GET" || body.is_empty()),
            "Use a single line of up to 2048 bytes and leave the GET body empty"
        );
        if mime == "application/json" && !body.is_empty() {
            serde_json::from_str::<V>(body).context("Check the JSON body")?;
        }
        Ok(Self {
            id: label(id)?,
            url: url.to_string(),
            method: method.to_string(),
            mime: mime.to_string(),
            body: body.to_string(),
        })
    }
    fn matches(&self, request: &Request) -> bool {
        match request {
            Request::Rest(s) => {
                self.method == s.method
                    && self.url == s.url
                    && self.body == s.body
                    && self.mime == s.mime
            }
            Request::Emit(id, values) => {
                self.id == *id
                    && values.as_ref().is_none_or(|v| {
                        self.mime == "application/json"
                            && serde_json::from_str::<V>(&self.body).ok().as_ref() == Some(v)
                    })
            }
        }
    }
}
impl Request {
    pub(in crate::api) fn parse(v: &V) -> Result<Self> {
        let opt = |key: &str| -> Result<&str> {
            match v.get(key) {
                None => Ok(""),
                Some(s) => s.as_str().context("Expected string"),
            }
        };
        if v["action"] == "send_rest_command" {
            return Ok(Self::Rest(Signal::new(
                "legacy",
                opt("url")?,
                opt("method")?,
                opt("contentType")?,
                opt("payload")?,
            )?));
        }
        let id = label(opt("emitter")?)?;
        ensure!(
            opt("template")?.is_empty() && opt("data")?.is_empty() && v.get("url").is_none(),
            "Template overrides unavailable"
        );
        let Some(values) = v.get("templateValues") else {
            return Ok(Self::Emit(id, None));
        };
        let list = values.as_array().context("Expected template values")?;
        ensure!(list.len() <= 32, "Too many template values");
        let mut map = serde_json::Map::new();
        for entry in list {
            let name = entry["name"].as_str().context("Missing field name")?;
            let value = entry["value"].as_str().context("Missing text value")?;
            ensure!(
                !name.is_empty()
                    && clean(name, 64)
                    && clean(value, 2048)
                    && map.insert(name.into(), V::String(value.into())).is_none(),
                "Invalid or duplicate field"
            );
        }
        Ok(Self::Emit(id, (!map.is_empty()).then_some(V::Object(map))))
    }
}
pub(super) struct Grant {
    pub signal: Signal,
    pub at: Instant,
}
impl Grant {
    pub(super) fn eligible(&self, request: &Request, arrival: Instant, now: Instant) -> bool {
        arrival >= self.at
            && arrival <= now
            && now.duration_since(self.at) < Duration::from_secs(30)
            && self.signal.matches(request)
    }
}
