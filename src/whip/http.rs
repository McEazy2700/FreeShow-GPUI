//! WHIP signaling for a single publishing session. HTTPS uses the same
//! verified name and pinned TCP address for both POST and DELETE. Never
//! follow redirects, pass a Link header to the peer, or log SDP or paths.
mod origin;
#[cfg(test)]
mod tests;
mod transport;

use anyhow::{Context, Result, ensure};
use origin::Origin;
use std::{
    net::{IpAddr, SocketAddr},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering::Acquire},
    },
    time::{Duration, Instant},
};
use transport::Connection;
use zeroize::Zeroizing;

const LIMIT: usize = 64 * 1024;
const BAD: &str = "Invalid WHIP signaling response";
const URL_ERROR: &str = "Enter a valid WHIP URL. Use HTTPS or a private numeric address.";

pub(super) fn public(ip: IpAddr) -> bool {
    origin::public(ip)
}

pub(crate) struct Target {
    origin: Origin,
    path: Zeroizing<String>,
    token: Zeroizing<String>,
    pinned: OnceLock<SocketAddr>,
}
impl Target {
    pub(crate) fn parse(url: &str, token: &str) -> Result<Self> {
        ensure!(
            token.len() <= 4096 && token.bytes().all(|b| b.is_ascii_graphic()),
            "Invalid WHIP bearer token"
        );
        let (origin, path) = Origin::parse(url)?;
        Ok(Self {
            origin,
            path,
            token: Zeroizing::new(token.into()),
            pinned: OnceLock::new(),
        })
    }
    /// Nothing from the request path, query, token or SDP is displayable.
    pub(crate) fn server(&self) -> String {
        self.origin.display()
    }
    pub(super) fn resolve(&self, stop: &AtomicBool) -> Result<SocketAddr> {
        ensure!(!stop.load(Acquire), "WHIP cancelled");
        if let Some(addr) = self.pinned.get() {
            return Ok(*addr);
        }
        let addr = self.origin.resolve(stop)?;
        Ok(*self.pinned.get_or_init(|| addr))
    }
    pub(super) fn publish(
        self,
        address: SocketAddr,
        offer: &str,
        stop: &AtomicBool,
    ) -> Result<Session> {
        ensure!(
            self.pinned.get() == Some(&address),
            "WHIP destination changed"
        );
        ensure!(sdp(offer), "Invalid WHIP offer");
        let mut conn = Connection::open(&self.origin, address, stop, Duration::from_secs(15))?;
        conn.send(&self.origin, &self.path, &self.token, Some(offer))?;
        let header = conn.header()?;
        ensure!(
            matches!(header.status, 200 | 201),
            "WHIP server refused publication"
        );
        let resource = self.origin.resource(
            &self.path,
            header
                .location
                .as_deref()
                .context("Missing WHIP resource location")?,
        )?;
        // Past this point the server allocated a same-origin resource. Keep
        // cleanup armed even when validation, cancellation or peer setup fails.
        let mut session = Session {
            origin: self.origin,
            address,
            resource,
            token: self.token,
            active: true,
            answer: Default::default(),
        };
        let response = conn.answer(header);
        drop(conn);
        let body = response?;
        let answer = std::str::from_utf8(&body)
            .ok()
            .filter(|v| sdp(v))
            .context("Invalid WHIP answer")?;
        ensure!(!stop.load(Acquire), "WHIP cancelled");
        session.answer = Zeroizing::new(answer.into());
        Ok(session)
    }
}

fn sdp(value: &str) -> bool {
    (5..=LIMIT).contains(&value.len())
        && value.lines().next() == Some("v=0")
        && value.lines().any(|line| line.starts_with("m="))
        && value
            .lines()
            .all(|line| line.len() <= 8192 && line.bytes().all(|v| v == 9 || (v >= 32 && v != 127)))
}

pub(super) struct Session {
    origin: Origin,
    address: SocketAddr,
    resource: Zeroizing<String>,
    token: Zeroizing<String>,
    active: bool,
    pub answer: Zeroizing<String>,
}
impl Session {
    pub fn close(mut self) -> Result<()> {
        self.delete()
    }
    fn delete(&mut self) -> Result<()> {
        if !std::mem::take(&mut self.active) {
            return Ok(());
        }
        let stop = AtomicBool::new(false);
        let mut conn = Connection::open(&self.origin, self.address, &stop, Duration::from_secs(3))?;
        conn.send(&self.origin, &self.resource, &self.token, None)?;
        ensure!(
            matches!(conn.header()?.status, 200..=204 | 404 | 410),
            "WHIP resource release failed"
        );
        Ok(())
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.delete();
    }
}

fn check(stop: &AtomicBool, deadline: Instant) -> Result<()> {
    ensure!(!stop.load(Acquire), "WHIP cancelled");
    ensure!(Instant::now() < deadline, "WHIP server timed out");
    Ok(())
}
