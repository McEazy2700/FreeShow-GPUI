use super::*;
use std::fs;

// Deterministic, valid PDFs with an xref table and synthetic vector and text
// content. No Office software, PDF utilities, fonts or network fixtures.
fn fixture(pages: &[(&str, &str)], extra: Option<&str>) -> Vec<u8> {
    let ids = (0..pages.len())
        .map(|i| format!("{} 0 R", 4 + i * 2))
        .collect::<Vec<_>>()
        .join(" ");
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{ids}] /Count {} >>", pages.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for (page, body) in pages {
        let content = objects.len() + 2;
        objects.push(format!("<< /Type /Page /Parent 2 0 R {page} /Resources << /Font << /F1 3 0 R >> >> /Contents {content} 0 R >>"));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{body}\nendstream",
            body.len()
        ));
    }
    if let Some(value) = extra {
        objects.push(value.to_owned());
    }
    let mut data = String::from("%PDF-1.6\n");
    let mut entries = String::from("0000000000 65535 f \n");
    for (i, object) in objects.iter().enumerate() {
        entries.push_str(&format!("{:010} 00000 n \n", data.len()));
        data.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = data.len();
    let n = objects.len() + 1;
    data.push_str(&format!(
        "xref\n0 {n}\n{entries}trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    ));
    data.into_bytes()
}

fn use_layout(show: &mut Show, name: &str) {
    let key = show.data["layouts"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, l)| l["name"] == name)
        .unwrap()
        .0
        .clone();
    show.data["settings"]["activeLayout"] = json!(key);
    show.compile().unwrap();
}

#[test]
fn renders_vector_art_text_and_reuses_png_files_across_views() {
    let folder = tempfile::tempdir().unwrap();
    let imports = folder.path().join("imports");
    let path = folder.path().join("Lecture.pdf");
    fs::write(
        &path,
        fixture(
            &[
                (
                    "/MediaBox [0 0 960 540]",
                    "1 0 0 rg 0 0 480 540 re f 0 0 0 rg BT /F1 48 Tf 550 200 Td (Office) Tj ET",
                ),
                (
                    "/MediaBox [0 0 300 600]",
                    "0 1 0 rg 0 300 300 300 re f 0 0 1 rg 0 0 300 300 re f",
                ),
                (
                    "/MediaBox [0 0 400 800] /CropBox [0 0 200 800] /Rotate 90",
                    "0 0 1 rg 0 0 400 800 re f",
                ),
            ],
            None,
        ),
    )
    .unwrap();
    let mut show = convert(&path, &imports).unwrap();
    assert_eq!(show.name(), "Lecture");
    assert_eq!(show.cues.len(), 3);
    assert_eq!(show.data["layouts"][show.layout()]["name"], "Full pages");
    let files = show
        .cues
        .iter()
        .map(|cue| cue.layers[0].image.clone().unwrap())
        .collect::<Vec<_>>();
    assert!(files.iter().all(|f| f.starts_with(&imports)));
    let first = image::open(&files[0]).unwrap().into_rgb8();
    assert_eq!(first.dimensions(), (1920, 1080));
    assert_eq!(first.get_pixel(10, 10).0, [255, 0, 0]);
    assert_eq!(first.get_pixel(1750, 100).0, [255; 3]);
    assert!(
        first
            .enumerate_pixels()
            .any(|(x, _, c)| x > 1000 && c.0 == [0; 3])
    );
    let portrait = image::open(&files[1]).unwrap().into_rgb8();
    assert_eq!(portrait.dimensions(), (1080, 2160));
    assert_eq!(portrait.get_pixel(100, 100).0, [0, 255, 0]);
    assert_eq!(portrait.get_pixel(100, 2000).0, [0, 0, 255]);
    assert_eq!(image::image_dimensions(&files[2]).unwrap(), (3840, 960));
    use_layout(&mut show, "Split pages");
    assert_eq!(show.cues.len(), 5);
    assert_eq!(show.cues[1].layers[0].image.as_ref(), Some(&files[1]));
    assert_eq!(show.cues[2].layers[0].image.as_ref(), Some(&files[1]));
    assert_eq!(show.cues[2].layers[0].bounds, [0., -1080., 1920., 2160.]);
    assert_eq!(show.cues[4].layers[0].bounds, [-1920., 0., 3840., 1080.]);
    use_layout(&mut show, "Two pages");
    assert_eq!(show.cues.len(), 2);
    assert_eq!(show.cues[0].layers.len(), 2);
    assert_eq!(show.cues[0].layers[1].bounds, [960., 0., 960., 1080.]);
    assert_eq!(show.cues[1].layers[0].image.as_ref(), Some(&files[2]));
    let restored = Show::parse(std::str::from_utf8(&show.export().unwrap()).unwrap()).unwrap();
    assert_eq!(restored.data, show.data);
    assert_eq!(fs::read_dir(files[0].parent().unwrap()).unwrap().count(), 3);
}

#[test]
fn rejects_broken_or_excessive_inputs_without_leaving_imports() {
    let folder = tempfile::tempdir().unwrap();
    let imports = folder.path().join("imports");
    let path = folder.path().join("Invalid.pdf");
    let ordinary = ("/MediaBox [0 0 160 90]", "0 0 100 90 re f");
    for (input, reason) in [
        (b"not a PDF".to_vec(), "header"),
        (
            fixture(&[("/MediaBox [0 0 100 999999]", "q Q")], None),
            "14,400",
        ),
        (fixture(&[ordinary; 201], None), "200 pages"),
        (
            fixture(
                &[ordinary],
                Some(
                    "<< /Type /XObject /Subtype /Image /Width 99999 /Height 99999 /Length 1 >>\nstream\nx\nendstream",
                ),
            ),
            "megapixels",
        ),
    ] {
        fs::write(&path, input).unwrap();
        let err = convert(&path, &imports)
            .err()
            .expect("expected malformed input error");
        assert!(err.to_string().contains(reason), "{err:#}");
    }
    File::create(&path).unwrap().set_len(MAX_INPUT + 1).unwrap();
    assert!(
        convert(&path, &imports)
            .err()
            .unwrap()
            .to_string()
            .contains("48 MiB")
    );
    assert!(!imports.exists() || fs::read_dir(&imports).unwrap().count() == 0);
}

#[test]
fn aspect_ratio_changes_only_the_affected_pages() {
    assert!(matches!(
        Plan::for_page(160., 90.).unwrap().split,
        Split::None
    ));
    assert!(matches!(
        Plan::for_page(400., 300.).unwrap().split,
        Split::Vertical(1440)
    ));
    assert!(matches!(
        Plan::for_page(300., 100.).unwrap().split,
        Split::Horizontal(3240)
    ));
    assert!(Plan::for_page(0., 100.).is_err());
}
