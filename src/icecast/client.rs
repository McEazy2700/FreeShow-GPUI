//! A source PUT is a continuous request body. Never follow a redirect or
//! publish any audio before Icecast acknowledges the request.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Acquire},
    },
    time::Duration,
};
use url::Url;
use zeroize::Zeroizing;
#[derive(PartialEq)]
pub(super) struct Target {
    pub url: Url,
    password: Zeroizing<String>,
}
impl Target {
    pub fn parse(address: &str, pass: &str) -> Result<Self> {
        ensure!(
            (1..=512).contains(&pass.len()) && !pass.contains(char::is_control),
            "Enter the Icecast source password"
        );
        ensure!(
            address.len() <= 1024
                && address.is_ascii()
                && !address.contains(|c: char| c.is_control()
                    || c.is_whitespace()
                    || matches!(c, '@' | '\\' | '%' | '?' | '#')),
            "Use a server URL without credentials or parameters"
        );
        let url = Url::parse(address).context("Enter the complete Icecast URL")?;
        let private = match url.host().context("Enter the server")? {
            url::Host::Ipv4(ip) => ip.is_private() || ip.is_loopback(),
            url::Host::Ipv6(ip) => ip.is_loopback() || ip.is_unique_local(),
            _ => false,
        };
        ensure!(
            url.scheme() == "https" || (url.scheme() == "http" && private),
            "Use HTTPS or a local network IP address"
        );
        ensure!(
            url.port() != Some(0)
                && url.path().len() > 1
                && url
                    .path()
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_./~".contains(&b))
                && !url.path().ends_with('/')
                && url.as_str() == address,
            "Use the exact server and mount path, for example https://radio.example.org/stream.opus"
        );
        Ok(Self {
            url,
            password: Zeroizing::new(pass.into()),
        })
    }
    fn login(&self, io: &mut (impl Read + Write), stop: &AtomicBool) -> Result<()> {
        ensure!(!stop.load(Acquire), "Cancelled");
        let raw = Zeroizing::new(format!("source:{}", self.password.as_str()));
        let token = Zeroizing::new(STANDARD.encode(raw.as_bytes()));
        let host = &self.url[url::Position::BeforeHost..url::Position::AfterPort];
        write!(
            io,
            "PUT {} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Basic {}\r\nContent-Type: audio/ogg; codecs=opus\r\nIce-Name: FreeShow Audio Stream\r\nIce-Genre: Live\r\nIce-Public: 0\r\nExpect: 100-continue\r\nUser-Agent: FreeShow-GPUI\r\n\r\n",
            self.url.path(),
            token.as_str()
        )?;
        io.flush()?;
        let mut header = [0; 8192];
        let mut n = 0;
        let start = std::time::Instant::now();
        loop {
            ensure!(
                n < header.len() && start.elapsed() < Duration::from_secs(6) && !stop.load(Acquire),
                "Icecast handshake ended"
            );
            let len = io.read(&mut header[n..])?;
            ensure!(len != 0, "Icecast closed the connection");
            n += len;
            if header[..n].windows(4).any(|s| s == b"\r\n\r\n") {
                break;
            }
        }
        let status = header[..n]
            .split(|&c| c == b'\r')
            .next()
            .unwrap_or_default();
        ensure!(
            status.starts_with(b"HTTP/1.1 ") || status.starts_with(b"HTTP/1.0 "),
            "Invalid Icecast response"
        );
        match status[9..].split(|&c| c == b' ').next() {
            Some(b"100" | b"200") => Ok(()),
            Some(b"401" | b"403") => {
                anyhow::bail!("Icecast refused the source. Check the mount and password.")
            }
            Some(b"409") => anyhow::bail!("This mount is already in use"),
            _ => anyhow::bail!("Icecast rejected this stream"),
        }
    }
    pub fn connect(self, stop: &AtomicBool) -> Result<Box<dyn Write>> {
        let server = self.url.host_str().unwrap().trim_matches(&['[', ']'][..]);
        let port = self.url.port_or_known_default().unwrap();
        let timeout = Duration::from_secs(5);
        let stream = (server, port)
            .to_socket_addrs()?
            .take(4)
            .take_while(|_| !stop.load(Acquire))
            .find_map(|addr| TcpStream::connect_timeout(&addr, timeout).ok())
            .context("Could not reach Icecast")?;
        stream.set_write_timeout(Some(timeout))?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_nodelay(true)?;
        if self.url.scheme() == "https" {
            let mut trust = rustls::RootCertStore::empty();
            trust.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
            #[allow(deprecated)]
            let config = rustls::ClientConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(trust)
            .with_no_client_auth();
            let client =
                rustls::ClientConnection::new(Arc::new(config), server.to_owned().try_into()?)?;
            let mut io = rustls::StreamOwned::new(client, stream);
            self.login(&mut io, stop)?;
            Ok(Box::new(io))
        } else {
            let mut io = stream;
            self.login(&mut io, stop)?;
            Ok(Box::new(io))
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_public_plaintext_no_hidden_destinations() {
        for bad in [
            "http://example.org/a",
            "http://1.1.1.1/a",
            "http://localhost/a",
            "ftp://127.0.0.1/a",
            "https://a:b@host/a",
            "https://example.org/",
            "https://example.org/a#x",
            "https://example.org/a?token=x",
            "http://127.0.0.1/a\r\n",
            "https://example.org/../a",
            "http://127.1/a",
            "https://example.org:0/a",
        ] {
            assert!(Target::parse(bad, "abc").is_err(), "{bad}");
        }
        for ok in [
            "https://example.org/mount",
            "http://127.0.0.1:8000/stream.opus",
            "http://[::1]/a",
            "http://192.168.1.2/test",
        ] {
            assert!(Target::parse(ok, "abc").is_ok(), "{ok}");
            assert!(Target::parse(ok, "").is_err());
        }
    }
}
