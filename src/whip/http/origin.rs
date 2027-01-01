use super::{BAD, URL_ERROR, check};
use anyhow::{Context, Result, bail, ensure};
use std::{
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    sync::{atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};
use url::Host;
use zeroize::Zeroizing;

/// Exclude private, translation, documentation, link-local, special-purpose
/// and multicast ranges from both DNS and public ICE destination selection.
pub(super) fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            a != 0
                && a < 224
                && !v.is_private()
                && !v.is_loopback()
                && !v.is_link_local()
                && !v.is_documentation()
                && !matches!(
                    (a, b, c),
                    (100, 64..=127, _) | (192, 0, 0) | (192, 88, 99) | (198, 18..=19, _)
                )
        }
        IpAddr::V6(v) => {
            let [a, b, ..] = v.segments();
            (0x2000..=0x3fff).contains(&a)
                && !matches!(
                    (a, b),
                    (0x2001, 0..=0x1ff | 0x0db8) | (0x2002, _) | (0x3fff, 0..=0x0fff)
                )
        }
    }
}
fn local(ip: IpAddr) -> bool {
    ip.is_loopback()
        || match ip {
            IpAddr::V4(v) => v.is_private(),
            IpAddr::V6(v) => v.is_unique_local(),
        }
}

#[derive(PartialEq)]
pub(super) struct Origin {
    pub secure: bool,
    pub host: String,
    port: u16,
}
fn path_ok(s: &str) -> bool {
    if !s.starts_with('/')
        || s.starts_with("//")
        || s.len() > 4096
        || !s
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'\\' | b'#'))
    {
        return false;
    }
    let path = s.split('?').next().unwrap_or_default();
    if path.split('/').any(|v| matches!(v, "." | "..")) {
        return false;
    }
    for (i, _) in s.match_indices('%') {
        let Some(digits) = s.get(i + 1..i + 3) else {
            return false;
        };
        if !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
            return false;
        }
        let Ok(n) = u8::from_str_radix(digits, 16) else {
            return false;
        };
        if n < 32 || n == 127 || n == b'\\' || (i < path.len() && n == b'.') {
            return false;
        }
    }
    true
}
impl Origin {
    pub fn parse(url: &str) -> Result<(Self, Zeroizing<String>)> {
        ensure!(url.len() <= 4352 && url.is_ascii(), URL_ERROR);
        let (scheme, rest) = url.split_once("://").context(URL_ERROR)?;
        ensure!(matches!(scheme, "https" | "http"), URL_ERROR);
        let secure = scheme == "https";
        let (authority, path) = rest.split_at(rest.find('/').context(URL_ERROR)?);
        ensure!(
            !authority.is_empty()
                && authority.len() <= 260
                && authority
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-.:[]".contains(&b))
                && path_ok(path),
            URL_ERROR
        );
        let split = if authority.starts_with('[') {
            authority.find(']').context(URL_ERROR)? + 1
        } else {
            authority.find(':').unwrap_or(authority.len())
        };
        let (host, p) = authority.split_at(split);
        let port = if p.is_empty() {
            if secure { 443 } else { 80 }
        } else {
            let n = p.strip_prefix(':').context(URL_ERROR)?;
            ensure!(
                n.len() <= 5 && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()),
                URL_ERROR
            );
            n.parse::<u16>()
                .ok()
                .filter(|v| *v != 0)
                .context(URL_ERROR)?
        };
        let parsed = Host::parse(host).map_err(|_| anyhow::anyhow!(URL_ERROR))?;
        ensure!(parsed.to_string().eq_ignore_ascii_case(host), URL_ERROR);
        let ip = match &parsed {
            Host::Ipv4(v) => Some(IpAddr::V4(*v)),
            Host::Ipv6(v) => Some(IpAddr::V6(*v)),
            Host::Domain(name) => {
                ensure!(
                    secure
                        && name.len() <= 253
                        && name.split('.').all(|s| (1..=63).contains(&s.len())
                            && !s.starts_with('-')
                            && !s.ends_with('-')),
                    URL_ERROR
                );
                None
            }
        };
        let host = if let Some(ip) = ip {
            ensure!(local(ip) || (secure && public(ip)), URL_ERROR);
            ip.to_string()
        } else {
            parsed.to_string()
        };
        Ok((Self { secure, host, port }, Zeroizing::new(path.into())))
    }
    pub fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
    pub fn display(&self) -> String {
        format!(
            "{}://{}",
            if self.secure { "https" } else { "http" },
            self.authority()
        )
    }
    pub fn resolve(&self, stop: &AtomicBool) -> Result<SocketAddr> {
        if let Ok(ip) = self.host.parse::<IpAddr>() {
            return Ok(SocketAddr::new(ip, self.port));
        }
        ensure!(self.secure, URL_ERROR);
        let deadline = Instant::now() + Duration::from_secs(5);
        let (tx, rx) = mpsc::sync_channel(1);
        let name = self.host.clone();
        let port = self.port;
        std::thread::Builder::new()
            .name("whip-resolver".into())
            .spawn(move || {
                let answer = (name.as_str(), port)
                    .to_socket_addrs()
                    .ok()
                    .and_then(|addresses| {
                        addresses
                            .take(16)
                            .filter(|addr| super::public(addr.ip()))
                            .min_by_key(|a| a.is_ipv6())
                    });
                let _ = tx.send(answer);
            })
            .context("WHIP resolver unavailable")?;
        loop {
            check(stop, deadline)?;
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Some(result)) => return Ok(result),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                _ => bail!("No public address found for this WHIP server"),
            }
        }
    }
    pub fn resource(&self, base: &str, value: &str) -> Result<Zeroizing<String>> {
        ensure!(
            (1..=4096).contains(&value.len()) && value.is_ascii() && !value.starts_with("//"),
            BAD
        );
        let target = if value.starts_with('/') {
            Zeroizing::new(value.to_owned())
        } else if value.starts_with("https://") || value.starts_with("http://") {
            let (origin, path) = Self::parse(value)?;
            ensure!(
                self == &origin,
                "WHIP resource must use the original server"
            );
            path
        } else {
            ensure!(
                !value
                    .split(['?', '/'])
                    .next()
                    .unwrap_or_default()
                    .contains(':'),
                BAD
            );
            let path = base.split('?').next().context(BAD)?;
            let prefix = if value.starts_with('?') {
                path
            } else {
                &path[..path.rfind('/').context(BAD)? + 1]
            };
            let mut out = Zeroizing::new(String::with_capacity(prefix.len() + value.len()));
            out.push_str(prefix);
            out.push_str(value.strip_prefix("./").unwrap_or(value));
            out
        };
        ensure!(
            path_ok(&target) && target.as_str() != base,
            "Invalid WHIP session location"
        );
        Ok(target)
    }
}
