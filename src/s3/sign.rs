//! The supported subset of S3 has no query parameters, redirects or cookies.
//! Sign the exact encoded path and request headers that Hyper will transmit.
use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use hyper::{
    HeaderMap, Method,
    header::{HeaderName, HeaderValue},
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use url::Url;
use zeroize::Zeroizing;

pub(super) struct Credentials {
    pub access: Zeroizing<String>,
    pub secret: Zeroizing<String>,
    pub token: Zeroizing<String>,
}
impl Credentials {
    pub fn check(&self) -> Result<()> {
        ensure!(
            (1..=128).contains(&self.access.len())
                && self
                    .access
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
            "Enter the access key ID"
        );
        ensure!(
            (1..=512).contains(&self.secret.len())
                && self.secret.bytes().all(|b| b.is_ascii_graphic()),
            "Enter the secret key without spaces"
        );
        ensure!(
            self.token.len() <= 4096 && self.token.bytes().all(|b| b.is_ascii_graphic()),
            "Invalid session token"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Location {
    pub host: String,
    region: String,
    base: String,
}
fn component(s: &str) -> bool {
    !s.is_empty()
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.as_bytes()[s.len() - 1].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn encode(s: &str) -> String {
    let mut out = String::new();
    const HEX: &[u8] = b"0123456789ABCDEF";
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
    }
    out
}
impl Location {
    pub fn parse(endpoint: &str, region: &str, bucket: &str, prefix: &str) -> Result<Self> {
        let raw = endpoint.trim();
        let endpoint = raw.trim_end_matches('/');
        ensure!(
            raw.is_empty() || !endpoint.is_empty(),
            "Enter a server name or leave the endpoint blank"
        );
        let region = match region.trim() {
            "" => "us-east-1",
            s => s,
        };
        ensure!(
            region.len() <= 64 && component(region),
            "Enter a valid region such as us-east-1 or auto"
        );
        let bucket = bucket.trim().trim_matches('/');
        let (bucket, embedded) = bucket.split_once('/').unwrap_or((bucket, ""));
        ensure!(
            (3..=63).contains(&bucket.len())
                && bucket.split('.').all(component)
                && bucket.parse::<std::net::Ipv4Addr>().is_err(),
            "Enter a valid lowercase bucket name"
        );
        ensure!(
            embedded.is_empty() || prefix.trim().is_empty(),
            "Use just one prefix field"
        );
        let prefix = if embedded.is_empty() {
            prefix.trim()
        } else {
            embedded
        }
        .trim_matches('/');
        ensure!(
            prefix.len() <= 768
                && !prefix.chars().any(char::is_control)
                && (prefix.is_empty()
                    || prefix
                        .split('/')
                        .all(|v| !matches!(v, "" | "." | "..") && !v.contains('\\'))),
            "Invalid backup prefix"
        );
        let (host, mut base) = if endpoint.is_empty() {
            let suffix = if region.starts_with("cn-") {
                "amazonaws.com.cn"
            } else {
                "amazonaws.com"
            };
            if bucket.contains('.') {
                (format!("s3.{region}.{suffix}"), format!("/{bucket}/"))
            } else {
                (format!("{bucket}.s3.{region}.{suffix}"), "/".into())
            }
        } else {
            let authority = endpoint.strip_prefix("https://").unwrap_or(endpoint);
            ensure!(
                authority.len() <= 255
                    && authority
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
                    && !authority.ends_with(':'),
                "Use an HTTPS server name and optional port only"
            );
            let url = Url::parse(&format!("https://{authority}/"))
                .map_err(|_| anyhow::anyhow!("Invalid HTTPS endpoint"))?;
            ensure!(
                url.host().is_some() && url.port() != Some(0),
                "Invalid HTTPS endpoint"
            );
            let host = url[url::Position::BeforeHost..url::Position::AfterPort].to_owned();
            (host, format!("/{bucket}/"))
        };
        if !prefix.is_empty() {
            base.push_str(&encode(prefix));
            base.push('/');
        }
        Ok(Self {
            host,
            region: region.into(),
            base,
        })
    }
    pub fn path(&self, key: &str) -> String {
        format!("{}{key}", self.base)
    }
    pub fn target(&self, key: &str) -> String {
        format!("https://{}{}", self.host, self.path(key))
    }
}
fn mac(key: &[u8], text: &str) -> Zeroizing<[u8; 32]> {
    let mut h = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    h.update(text.as_bytes());
    Zeroizing::new(h.finalize().into_bytes().into())
}

pub(super) fn signed(
    location: &Location,
    credentials: &Credentials,
    method: Method,
    path: &str,
    body: &[u8],
    now: DateTime<Utc>,
) -> Result<HeaderMap> {
    credentials.check()?;
    let date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let digest = hex::encode(Sha256::digest(body));
    let mut values = BTreeMap::from([
        ("host", location.host.as_str()),
        ("x-amz-content-sha256", &digest),
        ("x-amz-date", &date),
    ]);
    if !credentials.token.is_empty() {
        values.insert("x-amz-security-token", &credentials.token);
    }
    if method == Method::PUT {
        values.insert("content-type", "application/zip");
        values.insert("if-none-match", "*");
    }
    let auth = authorization(
        credentials,
        &location.region,
        method,
        path,
        "",
        &values,
        &date,
        &digest,
    );
    values.insert("authorization", &auth);
    let mut headers = HeaderMap::new();
    for (key, val) in values {
        let mut value =
            HeaderValue::from_str(val).map_err(|_| anyhow::anyhow!("Invalid request headers"))?;
        value.set_sensitive(matches!(key, "authorization" | "x-amz-security-token"));
        headers.insert(HeaderName::from_static(key), value);
    }
    Ok(headers)
}
#[allow(clippy::too_many_arguments)]
fn authorization(
    credentials: &Credentials,
    region: &str,
    method: Method,
    path: &str,
    query: &str,
    headers: &BTreeMap<&str, &str>,
    date: &str,
    digest: &str,
) -> Zeroizing<String> {
    let day = &date[..8];
    let scope = format!("{day}/{region}/s3/aws4_request");
    let names = headers.keys().copied().collect::<Vec<_>>().join(";");
    let mut canonical = Zeroizing::new(format!("{method}\n{path}\n{query}\n"));
    for (key, val) in headers {
        canonical.push_str(key);
        canonical.push(':');
        canonical.push_str(val);
        canonical.push('\n');
    }
    canonical.push_str(&format!("\n{names}\n{digest}"));
    let hash = hex::encode(Sha256::digest(canonical.as_bytes()));
    let text = format!("AWS4-HMAC-SHA256\n{date}\n{scope}\n{hash}");
    let mut secret = Zeroizing::new(String::from("AWS4"));
    secret.push_str(&credentials.secret);
    let d = mac(secret.as_bytes(), day);
    let r = mac(&d[..], region);
    let service = mac(&r[..], "s3");
    let signing = mac(&service[..], "aws4_request");
    let signature = hex::encode(mac(&signing[..], &text).as_ref());
    Zeroizing::new(format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={names}, Signature={signature}",
        credentials.access.as_str()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aws_published_20130524_s3_v4_examples() {
        let creds = Credentials {
            access: Zeroizing::new("AKIAIOSFODNN7EXAMPLE".into()),
            secret: Zeroizing::new("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into()),
            token: Zeroizing::default(),
        };
        let date = "20130524T000000Z";
        let digest = hex::encode(Sha256::digest([]));
        let mut headers = BTreeMap::from([
            ("host", "examplebucket.s3.amazonaws.com"),
            ("x-amz-content-sha256", digest.as_str()),
            ("x-amz-date", date),
        ]);
        let list = authorization(
            &creds,
            "us-east-1",
            Method::GET,
            "/",
            "max-keys=2&prefix=J",
            &headers,
            date,
            &digest,
        );
        assert!(list.ends_with(
            "Signature=34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"
        ));
        headers.insert("range", "bytes=0-9");
        let get = authorization(
            &creds,
            "us-east-1",
            Method::GET,
            "/test.txt",
            "",
            &headers,
            date,
            &digest,
        );
        assert!(get.ends_with(
            "Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        ));
    }
}
