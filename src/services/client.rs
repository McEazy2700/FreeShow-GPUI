//! GET only, HTTPS only, one fixed origin. Never follow links supplied in
//! data or forward credentials to an address supplied by an imported plan.
use super::model::{Query, Sheet, number};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use http_body_util::{BodyExt, Empty};
use hyper::{
    Request,
    body::Bytes,
    header::{AUTHORIZATION, HeaderValue},
};
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use serde_json::Value as V;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use zeroize::Zeroizing;

const ORIGIN: &str = "https://api.planningcenteronline.com/services/v2";
pub(super) struct Auth(pub Zeroizing<String>, pub Zeroizing<String>);
impl Auth {
    pub fn validate(&self) -> Result<()> {
        for v in [&self.0, &self.1] {
            ensure!(
                (1..=512).contains(&v.len())
                    && v.bytes().all(|c| c.is_ascii_graphic() && c != b':'),
                "Enter a valid application ID and secret"
            );
        }
        Ok(())
    }
    fn request(&self, query: &Query, offset: usize) -> Result<Request<Empty<Bytes>>> {
        self.validate()?;
        let path = match query {
            Query::Services => "service_types?".to_string(),
            Query::Plans(s) => format!(
                "service_types/{}/plans?filter=future&order=sort_date&",
                number(&s.id)?
            ),
            Query::Items(s, p) => format!(
                "service_types/{}/plans/{}/items?",
                number(&s.id)?,
                number(&p.id)?
            ),
        };
        let pair = Zeroizing::new(format!("{}:{}", &*self.0, &*self.1));
        let mut header = Zeroizing::new(String::from("Basic "));
        STANDARD.encode_string(pair.as_bytes(), &mut header);
        let mut value = HeaderValue::from_bytes(header.as_bytes())?;
        value.set_sensitive(true);
        Ok(
            Request::get(format!("{ORIGIN}/{path}per_page=100&offset={offset}"))
                .header(AUTHORIZATION, value)
                .header(
                    "User-Agent",
                    "FreeShow-GPUI/0.1 (https://github.com/McEazy2700/FreeShow-GPUI)",
                )
                .header("Accept", "application/json")
                .body(Empty::new())?,
        )
    }
    fn detail(&self, query: &Query) -> Result<Request<Empty<Bytes>>> {
        let Query::Items(service, plan) = query else {
            bail!("Expected a selected plan")
        };
        let mut request = self.request(query, 0)?;
        *request.uri_mut() = format!(
            "{ORIGIN}/service_types/{}/plans/{}",
            number(&service.id)?,
            number(&plan.id)?
        )
        .parse()?;
        Ok(request)
    }
    pub fn load(self, mut query: Query, cancel: &AtomicBool) -> Result<Sheet> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(async {
            let work = async {
                // The workspace uses the Ring TLS provider on all supported platforms.
                #[allow(deprecated)]
                let tls = hyper_rustls::HttpsConnectorBuilder::new()
                    .with_provider_and_native_roots(rustls::crypto::ring::default_provider())
                    .map_err(|_| anyhow::anyhow!("System certificate store unavailable"))?
                    .https_only()
                    .enable_http1()
                    .build();
                let client = Client::builder(TokioExecutor::new())
                    .retry_canceled_requests(false)
                    .http1_max_buf_size(65536)
                    .build::<_, Empty<Bytes>>(tls);
                let mut rows = Vec::new();
                let mut left = 8 * 1024 * 1024usize;
                // Read the current title and date as well as the item order.
                // Both operations share the timeout and total byte budget.
                let details = matches!(query, Query::Items(..));
                for page in 0..(10 + usize::from(details)) {
                    ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
                    let detail = details && page == 0;
                    let request = if detail {
                        self.detail(&query)?
                    } else {
                        self.request(&query, rows.len())?
                    };
                    let reply = client.request(request).await.map_err(|_| {
                        anyhow::anyhow!(
                            "Could not connect to Planning Center. Check network and certificates."
                        )
                    })?;
                    match reply.status().as_u16() {
                        200 => {}
                        401 | 403 => {
                            bail!("Check the application ID, secret and Services permissions.")
                        }
                        429 => {
                            bail!("Planning Center rate limit reached. Wait before trying again.")
                        }
                        n => bail!("Planning Center returned HTTP {n}"),
                    }
                    let mut body = reply.into_body();
                    let mut data = vec![];
                    while let Some(frame) = body.frame().await {
                        if let Ok(chunk) =
                            frame.context("Incomplete Services response")?.into_data()
                        {
                            left = left
                                .checked_sub(chunk.len())
                                .context("Services response exceeds 8 MiB")?;
                            data.extend_from_slice(&chunk);
                        }
                    }
                    if detail {
                        update_plan(&mut query, &data)?;
                        continue;
                    }
                    if !append(&mut rows, &data)? {
                        return query.parse(rows);
                    }
                }
                bail!("More than ten pages. Choose a smaller service list.")
            };
            let work = tokio::time::timeout(Duration::from_secs(35), work);
            let mut task = std::pin::pin!(work);
            loop {
                ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
                if let Ok(result) =
                    tokio::time::timeout(Duration::from_millis(100), task.as_mut()).await
                {
                    return result.context("Services connection timed out")?;
                }
            }
        })
    }
}
fn update_plan(query: &mut Query, data: &[u8]) -> Result<()> {
    let Query::Items(service, plan) = query else {
        bail!("Select a plan first")
    };
    let mut doc: V = serde_json::from_slice(data).context("Invalid plan details")?;
    let row = doc
        .get_mut("data")
        .map(V::take)
        .context("Missing plan details")?;
    ensure!(
        row["id"] == plan.id
            && row["relationships"]["service_type"]["data"]
                .get("id")
                .is_none_or(|id| id == &service.id),
        "The service or plan changed"
    );
    let Sheet::List(_, mut choices) = Query::Plans(service.clone()).parse(vec![row])? else {
        bail!("Invalid plan details")
    };
    *plan = choices.pop().context("Missing plan details")?;
    Ok(())
}
fn append(rows: &mut Vec<V>, data: &[u8]) -> Result<bool> {
    let mut v: V = serde_json::from_slice(data).context("Invalid plan response")?;
    let more = !v["links"]["next"].is_null() || v["meta"]["next"]["offset"].is_number();
    let Some(V::Array(mut page)) = v.get_mut("data").map(V::take) else {
        bail!("Expected a Services list")
    };
    ensure!(
        page.len() <= 100 && (!more || !page.is_empty()),
        "Incomplete Services list"
    );
    rows.append(&mut page);
    if let Some(count) = v["meta"]["total_count"].as_u64() {
        ensure!(
            count <= 1000
                && if more {
                    count > rows.len() as u64
                } else {
                    count == rows.len() as u64
                },
            "Service list is too large or changed while loading."
        );
    }
    Ok(more)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::model::Choice;
    #[test]
    fn credentials_are_sensitive_and_only_sent_to_services() {
        let a = Auth(
            Zeroizing::new("test".into()),
            Zeroizing::new("fixture".into()),
        );
        let mut s = Choice {
            id: "123".into(),
            name: "Other".into(),
            date: "".into(),
        };
        let r = a.request(&Query::Items(s.clone(), s.clone()), 100).unwrap();
        assert_eq!(r.method(), "GET");
        assert_eq!(
            r.uri().to_string(),
            format!("{ORIGIN}/service_types/123/plans/123/items?per_page=100&offset=100")
        );
        assert!(r.headers()[AUTHORIZATION].is_sensitive());
        assert!(!format!("{r:?}").contains("Basic"));
        s.id = "../folder".into();
        assert!(a.request(&Query::Plans(s), 0).is_err());
    }
    #[test]
    fn plan_details_update_title_and_date_only_for_the_selected_service() {
        let auth = Auth(
            Zeroizing::new("test".into()),
            Zeroizing::new("fixture".into()),
        );
        let choice = |id: &str| Choice {
            id: id.into(),
            name: String::new(),
            date: String::new(),
        };
        let mut query = Query::Items(choice("4"), choice("73"));
        let request = auth.detail(&query).unwrap();
        assert_eq!(
            request.uri().to_string(),
            format!("{ORIGIN}/service_types/4/plans/73")
        );
        assert!(request.headers()[AUTHORIZATION].is_sensitive());
        let reply = |service: &str, plan: &str| {
            serde_json::to_vec(&serde_json::json!({"data":{"id":plan,"type":"Plan","relationships":{"service_type":{"data":{"id":service}}},"attributes":{"title":"Moved","sort_date":"2027-05-04T18:00:00Z"}}})).unwrap()
        };
        assert!(update_plan(&mut query, &reply("5", "73")).is_err());
        assert!(update_plan(&mut query, &reply("4", "74")).is_err());
        update_plan(&mut query, &reply("4", "73")).unwrap();
        let Query::Items(_, p) = query else { panic!() };
        assert_eq!(p.name, "Moved");
        assert_eq!(p.date, "2027-05-04");
    }

    #[test]
    fn does_not_trust_paging_links_or_return_partial_plans() {
        let mut rows = vec![];
        assert!(append(&mut rows, b"[]").is_err());
        assert!(append(&mut rows,br#"{"data":[{}],"links":{"next":"https://example.invalid/a"},"meta":{"total_count":2}}"#).unwrap());
        assert!(append(&mut rows, br#"{"data":[],"links":{"next":"anything"}}"#).is_err());
        assert!(append(&mut rows, br#"{"data":[],"meta":{"total_count":2}}"#).is_err());
        assert!(!append(&mut rows, br#"{"data":[{}],"meta":{"total_count":2}}"#).unwrap());
    }
}
