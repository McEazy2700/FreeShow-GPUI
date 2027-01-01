//! Requests operate exclusively on compressed, bounded session pixels.
//! No client-supplied path is ever passed to filesystem or codec APIs.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageFormat, codecs::jpeg::JpegEncoder};
const MAX_URL_BYTES: usize = 480 * 1024;
const MAX_RESIZED: usize = 8;

pub(super) struct Job {
    pub source: Arc<Snapshot>,
    pdf: bool,
    width: Option<u32>,
    height: Option<u32>,
    offset: usize,
    count: usize,
}
fn bounded(data: &V, key: &str, lo: u64, hi: u64) -> Result<Option<u64>> {
    data.get(key)
        .map(|v| {
            v.as_u64()
                .filter(|n| (lo..=hi).contains(n))
                .context("Invalid thumbnail dimension or range")
        })
        .transpose()
}
impl State {
    pub(super) fn request(&mut self, data: &V) -> Result<Job> {
        ensure!(!self.busy, "Request in progress");
        let pdf = match data["action"].as_str() {
            Some("get_thumbnail") => false,
            Some("get_pdf_thumbnails") => true,
            _ => anyhow::bail!("Invalid request"),
        };
        let object = data.as_object().context("Expected object")?;
        ensure!(
            object
                .keys()
                .all(|k| matches!(k.as_str(), "action" | "id" | "path" | "data")),
            "Unexpected fields"
        );
        let (key, by_path) = match (data.get("id"), data.get("path")) {
            (Some(V::String(id)), None) => (id, false),
            (None, Some(V::String(path))) => (path, true),
            _ => anyhow::bail!("Specify one target"),
        };
        ensure!(
            !key.is_empty() && key.len() <= 4096 && !key.chars().any(char::is_control),
            "Invalid target"
        );
        let source = self
            .enabled
            .iter()
            .find(|s| s.key == *key || by_path && s.path.to_str() == Some(key.as_str()))
            .context("Unknown target")?;
        ensure!(!pdf || source.kind == Kind::Pdf, "Choose a PDF");
        let opts = &data["data"];
        if data.get("data").is_some() {
            ensure!(
                opts.as_object().is_some_and(|v| v.keys().all(|k| matches!(
                    k.as_str(),
                    "width" | "height"
                ) || pdf
                    && matches!(k.as_str(), "offset" | "limit"))),
                "Invalid options"
            );
        }
        let width = bounded(opts, "width", 1, EDGE.into())?.map(|n| n as u32);
        let height = bounded(opts, "height", 1, EDGE.into())?.map(|n| n as u32);
        let offset = bounded(opts, "offset", 0, MAX_PAGES as u64)?.unwrap_or(0) as usize;
        let mut count = bounded(opts, "limit", 1, MAX_PAGES as u64)?.unwrap_or(if pdf {
            MAX_PAGES as u64
        } else {
            1
        }) as usize;
        ensure!(offset < source.pages.len(), "Page out of range");
        if width.is_some() || height.is_some() {
            ensure!(
                self.last_resize
                    .is_none_or(|last| last.elapsed() >= Duration::from_millis(100)),
                "Wait before resizing"
            );
            self.last_resize = Some(Instant::now());
            count = count.min(MAX_RESIZED);
        }
        Ok(Job {
            source: source.clone(),
            pdf,
            width,
            height,
            offset,
            count,
        })
    }
}

impl Job {
    fn encode(&self, page: &Page) -> Result<String> {
        let (w, h) = (self.width.unwrap_or(EDGE), self.height.unwrap_or(EDGE));
        let png = self.source.kind == Kind::Image;
        let format = if png {
            ImageFormat::Png
        } else {
            ImageFormat::Jpeg
        };
        let mut scaled = vec![];
        let bytes = if w < page.width || h < page.height {
            let raster = image::load_from_memory_with_format(&page.bytes, format)?.thumbnail(w, h);
            if png {
                raster.write_to(&mut std::io::Cursor::new(&mut scaled), format)?;
            } else {
                JpegEncoder::new_with_quality(&mut scaled, 82).encode_image(&raster)?;
            }
            &scaled
        } else {
            &page.bytes
        };
        ensure!(bytes.len() <= MAX_PAGE, "Thumbnail is too large");
        let mut url = String::with_capacity(bytes.len().div_ceil(3) * 4 + 32);
        url.push_str(if png {
            "data:image/png;base64,"
        } else {
            "data:image/jpeg;base64,"
        });
        STANDARD.encode_string(bytes, &mut url);
        Ok(url)
    }
    pub(super) fn render(&self, deadline: Instant) -> Result<V> {
        let mut pages = vec![];
        let mut left = MAX_URL_BYTES;
        for page in self.source.pages.iter().skip(self.offset).take(self.count) {
            ensure!(Instant::now() < deadline, "Request expired");
            let url = self.encode(page)?;
            let Some(available) = left.checked_sub(url.len() + 4) else {
                break;
            };
            left = available;
            pages.push(url);
        }
        ensure!(
            !pages.is_empty() && Instant::now() < deadline,
            "No thumbnail available"
        );
        let key = &self.source.key;
        if !self.pdf {
            return Ok(
                json!({"action":"get_thumbnail","path":key,"id":key,"data":pages.pop().unwrap()}),
            );
        }
        let end = self.offset + pages.len();
        let total = self.source.pages.len();
        let next = (end < total).then_some(end);
        Ok(json!({"action":"get_pdf_thumbnails","path":key,"id":key,
            "data":{"path":key,"pages":pages,"offset":self.offset,"pageCount":total,"nextOffset":next}}))
    }
}
