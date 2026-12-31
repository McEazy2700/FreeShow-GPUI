//! Session-only manual exchange of FreeShow backup ZIPs. Nothing in a show,
//! API request or imported setting can create a transfer or choose an endpoint.
mod archive;
use archive::check_zip;
mod client;
mod sign;
mod view;
use crate::catalog::migration::s3_review::Review;
use anyhow::{Result, ensure};
use client::{LIMIT, Object, Plan};
use hyper::body::Bytes;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;
pub(crate) use view::Panel;

struct Backup {
    data: Bytes,
    name: String,
    report: String,
    members: usize,
}
fn review(data: &[u8], label: &str) -> Result<Review> {
    Review::inspect(data, label).map_err(|_| {
        anyhow::anyhow!(
            "Unable to review the ZIP. Choose a valid full FreeShow backup with readable shows."
        )
    })
}
impl Backup {
    fn open(path: &Path) -> Result<Self> {
        let data = Review::uploaded_file(path, LIMIT)?;
        let members = check_zip(&data, true)?;
        let checked = review(&data, "backup.zip")?;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(|c| {
                !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
            .take(150)
            .collect();
        Ok(Self {
            name,
            data: Bytes::from(data),
            report: checked.summary(),
            members,
        })
    }
}
struct Approval {
    plan: Plan,
    upload: Option<Backup>,
}
enum Done {
    Checked(Approval),
    Downloaded(Review),
    Sent(String),
}
impl Approval {
    fn prepare(plan: Plan, file: &Path) -> Result<Done> {
        ensure!(
            matches!(plan.object, Object::Archive(_)),
            "Choose an archive destination"
        );
        let backup = Backup::open(file)?;
        Ok(Done::Checked(Self {
            plan,
            upload: Some(backup),
        }))
    }
    fn run(self, stop: &AtomicBool) -> Result<Done> {
        let target = self.plan.target();
        let object = self.plan.object;
        let body = self.plan.transfer(self.upload.map(|b| b.data), stop)?;
        ensure!(!stop.load(Ordering::Acquire), "Cancelled");
        if object.upload() {
            return Ok(Done::Sent(target));
        }
        check_zip(&body, false)?;
        Ok(Done::Downloaded(review(&body, &object.key())?))
    }
}
