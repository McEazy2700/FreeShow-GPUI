//! Validate declared geometry and stream expansion before rasterization.
//! These are document limits. They are not a process-wide allocator limit.
use anyhow::{Context, Result, ensure};
use flate2::read::ZlibDecoder;
use hayro::hayro_syntax::{
    Filter, Pdf,
    object::{Array, Name, Object, Stream},
};
use std::{
    collections::HashMap,
    io::{self, Read},
};

pub(super) const MIB: u64 = 1024 * 1024;
const MAX_STREAM: u64 = 48 * MIB;
const MAX_PIXELS: u64 = 16_000_000;

fn inflated(bytes: &[u8], limit: u64) -> Result<u64> {
    let mut zlib = ZlibDecoder::new(bytes).take(limit + 1);
    let len = io::copy(&mut zlib, &mut io::sink()).context("Invalid compressed PDF stream")?;
    ensure!(len <= limit, "PDF stream exceeds the decompression limit");
    Ok(len)
}

// Common PDF writers use ASCII85 as an outer transport for DEFLATE.
// Count the inner expansion with the same cap as a plain DEFLATE stream.
fn ascii85(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut group = 0u64;
    let mut used = 0;
    for &b in bytes {
        match b {
            b'~' => break,
            b'z' if used == 0 => out.extend_from_slice(&[0; 4]),
            b'!'..=b'u' => {
                group = group * 85 + u64::from(b - b'!');
                used += 1;
                if used == 5 {
                    out.extend_from_slice(&u32::try_from(group)?.to_be_bytes());
                    used = 0;
                    group = 0;
                }
            }
            0 | 9 | 10 | 12 | 13 | 32 => continue,
            _ => anyhow::bail!("Invalid ASCII85 PDF stream"),
        }
        ensure!(
            out.len() as u64 <= MAX_STREAM,
            "Oversized encoded PDF stream"
        );
    }
    ensure!(used != 1, "Incomplete ASCII85 group");
    if used > 1 {
        for _ in used..5 {
            group = group * 85 + 84;
        }
        out.extend_from_slice(&u32::try_from(group)?.to_be_bytes()[..used - 1]);
    }
    Ok(out)
}

pub(super) fn preflight(pdf: &Pdf) -> Result<()> {
    ensure!(pdf.len() <= 100_000, "PDF has over 100,000 objects");
    ensure!(
        (1..=200).contains(&pdf.pages().len()),
        "Import a PDF with 1 to 200 pages"
    );
    let mut streams = HashMap::new();
    let mut stream_left = 256 * MIB;
    let mut image_left = 128_000_000u64;
    for obj in pdf.objects() {
        let Object::Stream(s) = obj else {
            continue;
        };
        let dict = s.dict();
        let image = dict.get::<Name<'_>>(b"Subtype").as_deref() == Some(b"Image");
        if image {
            let width = dict.get::<u32>(b"Width").unwrap_or_default();
            let height = dict.get::<u32>(b"Height").unwrap_or_default();
            let pixels = u64::from(width) * u64::from(height);
            ensure!(
                width <= 16_384 && height <= 16_384 && (1..=MAX_PIXELS).contains(&pixels),
                "Embedded PDF image exceeds 16 megapixels or has invalid dimensions"
            );
            image_left = image_left
                .checked_sub(pixels)
                .context("PDF images exceed 128 megapixels")?;
        }
        let data = s.raw_data();
        let filters = s.filters();
        let limit = stream_left.min(MAX_STREAM);
        use Filter::*;
        let size = match filters.as_slice() {
            [] => data.len() as u64,
            [FlateDecode] => inflated(&data, limit)?,
            [Ascii85Decode, FlateDecode] => inflated(&ascii85(&data)?, limit)?,
            [Ascii85Decode] => ascii85(&data)?.len() as u64,
            [AsciiHexDecode] => data.len() as u64 / 2 + 1,
            [DctDecode]
            | [Ascii85Decode, DctDecode]
            | [CcittFaxDecode]
            | [Jbig2Decode]
            | [JpxDecode]
                if image =>
            {
                data.len() as u64
            }
            _ => anyhow::bail!("Unsupported PDF stream encoding {filters:?}"),
        };
        ensure!(
            size <= limit,
            "PDF streams exceed 48 MiB individually or 256 MiB together"
        );
        stream_left -= size;
        streams.insert(s.obj_id(), size);
    }

    // A page can concatenate multiple streams, including repeated references
    // to the same object. Limit their total before Hayro materializes them.
    let mut all = 64 * MIB;
    for (i, page) in pdf.pages().iter().enumerate() {
        let num = i + 1;
        for rect in [page.media_box(), page.intersected_crop_box()] {
            ensure!(
                (1.0..=14400.).contains(&rect.width())
                    && (1.0..=14400.).contains(&rect.height())
                    && [rect.x0, rect.y0, rect.x1, rect.y1]
                        .iter()
                        .all(|v| v.abs() <= 100000.),
                "Page {num} must be between 1 and 14,400 points per side"
            );
        }
        let mut left = 8 * MIB;
        let mut consume = |s: Stream<'_>| -> Result<()> {
            let n = streams
                .get(&s.obj_id())
                .context("Unresolved PDF content stream")?
                + 1;
            left = left
                .checked_sub(n)
                .with_context(|| format!("Page {num} has over 8 MiB of content"))?;
            all = all
                .checked_sub(n)
                .context("PDF page content exceeds 64 MiB")?;
            Ok(())
        };
        if let Some(stream) = page.raw().get::<Stream<'_>>(b"Contents") {
            consume(stream)?;
        } else if let Some(array) = page.raw().get::<Array<'_>>(b"Contents") {
            for (j, stream) in array.filter_iter::<Stream<'_>>().enumerate() {
                ensure!(j < 2048, "Page {num} references too many streams");
                consume(stream)?;
            }
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::{ascii85, inflated};
    use std::io::Write;
    #[test]
    fn checks_compression_before_render() {
        let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
        z.write_all(&[b' '; 65536]).unwrap();
        let data = z.finish().unwrap();
        assert_eq!(inflated(&data, 65536).unwrap(), 65536);
        assert!(inflated(&data, 65535).is_err());
        assert_eq!(ascii85(b"z!!!!!~>").unwrap(), [0; 8]);
        assert_eq!(ascii85(b"87cURD]j7BEbo80~>").unwrap(), b"Hello world!");
        assert!(ascii85(b"!!z~>").is_err());
    }
}
