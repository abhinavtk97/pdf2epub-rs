mod support;

use image::{ImageFormat, Rgb, RgbImage};
use std::io::Cursor;
use support::harness::{convert_ok, read_markdown, TempDir};
use support::pdf::{Font, OutlineEntry, PdfBuilder};
use support::validate::validate_outputs;

fn make_pattern_image(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        if x < w / 2 {
            Rgb([220, 30, 30])
        } else if y < h / 2 {
            Rgb([30, 200, 40])
        } else {
            Rgb([25, 40, 220])
        }
    })
}

fn encode_jpeg(img: &RgbImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut cursor = Cursor::new(&mut bytes);
    image::DynamicImage::ImageRgb8(img.clone())
        .write_to(&mut cursor, ImageFormat::Jpeg)
        .expect("encode jpeg");
    bytes
}

fn decode_png(bytes: &[u8]) -> RgbImage {
    image::load_from_memory(bytes)
        .expect("decode output image")
        .to_rgb8()
}

fn outline(pages: &[(&str, usize)]) -> Vec<OutlineEntry> {
    pages.iter().map(|(title, page)| OutlineEntry::new(1, *title, *page)).collect()
}

#[test]
fn test_embedded_jpeg_and_rgb_images_extract_with_dimensions_and_pixels() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    let rgb_img = make_pattern_image(32, 24);
    let rgb_id = pdf.add_rgb_image(32, 24, rgb_img.as_raw());
    let jpeg_img = RgbImage::from_pixel(40, 30, Rgb([20, 140, 220]));
    let jpeg_bytes = encode_jpeg(&jpeg_img);
    let jpeg_id = pdf.add_jpeg_image(40, 30, &jpeg_bytes);

    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 90.0, 12.0, Font::Helvetica, "This page introduces the image gallery without artwork.");
        p.text(50.0, 108.0, 12.0, Font::Helvetica, "The images appear on the following pages in order.");
    });
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 90.0, 12.0, Font::Helvetica, "A compressed RGB image is shown below.");
        p.image(rgb_id, 150.0, 150.0, 192.0, 144.0);
        p.text(50.0, 340.0, 12.0, Font::Helvetica, "The RGB image caption is intentionally plain text.");
    });
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 90.0, 12.0, Font::Helvetica, "A JPEG encoded image appears on this page.");
        p.image(jpeg_id, 150.0, 160.0, 200.0, 150.0);
        p.text(50.0, 350.0, 12.0, Font::Helvetica, "Both images should decode to clean PNG files.");
    });
    pdf.set_outline(outline(&[("Image Gallery", 1)]));
    let tmp = TempDir::new("raster");
    let input = tmp.write("raster.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["images"], 2, "report={}", report);
    assert_eq!(report["image_placements"], 2);
    assert_eq!(report["image_items"], 2);
    assert_eq!(report["cover_image"], serde_json::Value::Null);

    let mut dims = Vec::new();
    let mut rgb_checked = false;
    let mut jpeg_checked = false;
    for name in report["image_files"].as_array().unwrap() {
        let bytes = std::fs::read(out.join("images").join(name.as_str().unwrap())).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "extracted image must be PNG");
        let decoded = decode_png(&bytes);
        dims.push((decoded.width(), decoded.height()));
        if (decoded.width(), decoded.height()) == (32, 24) {
            // The RGB image has a red left half and green/blue right halves.
            assert_eq!(decoded.get_pixel(2, 2), &Rgb([220, 30, 30]));
            assert_eq!(decoded.get_pixel(2, 20), &Rgb([220, 30, 30]));
            assert_eq!(decoded.get_pixel(26, 2), &Rgb([30, 200, 40]));
            assert_eq!(decoded.get_pixel(26, 20), &Rgb([25, 40, 220]));
            rgb_checked = true;
        } else if (decoded.width(), decoded.height()) == (40, 30) {
            let px = decoded.get_pixel(20, 15);
            assert!(
                (px[0] as i32 - 20).abs() <= 45
                    && (px[1] as i32 - 140).abs() <= 45
                    && (px[2] as i32 - 220).abs() <= 45,
                "JPEG image content off: {:?}",
                px
            );
            jpeg_checked = true;
        }
    }
    dims.sort();
    assert_eq!(dims, vec![(32, 24), (40, 30)], "unexpected extracted image dimensions");
    assert!(rgb_checked && jpeg_checked, "both source images should be found");
    let md = read_markdown(&out, &input);
    assert_eq!(md.matches("](images/").count(), 2);
    validate_outputs(&out, &input, false);
}

#[test]
fn test_identical_image_deduped_and_page_one_image_is_cover() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    let cover_id = pdf.add_rgb_image(20, 28, make_pattern_image(20, 28).as_raw());
    let art = make_pattern_image(24, 16);
    let art_id = pdf.add_rgb_image(24, 16, art.as_raw());

    pdf.add_page(612.0, 792.0, |p| {
        p.image(cover_id, 180.0, 150.0, 200.0, 280.0);
    });
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 90.0, 12.0, Font::Helvetica, "First appearance of the repeated artwork below.");
        p.image(art_id, 180.0, 160.0, 200.0, 133.0);
    });
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 90.0, 12.0, Font::Helvetica, "Second appearance of the very same artwork.");
        p.image(art_id, 180.0, 180.0, 200.0, 133.0);
    });
    pdf.set_outline(outline(&[
        ("Front Cover", 1),
        ("Art Page One", 2),
        ("Art Page Two", 3),
    ]));
    let tmp = TempDir::new("dedupe");
    let input = tmp.write("dedupe.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["images"], 2, "duplicate art must be stored once: {}", report);
    assert_eq!(report["image_placements"], 3);
    assert_eq!(report["image_items"], 3);
    let cover = report["cover_image"].as_str().expect("cover_image filename").to_string();
    assert_eq!(cover, "cover.png");
    let images: Vec<String> = report["image_files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(images.len(), 2);
    // The art file is referenced by two different XHTML sections, same file.
    let summary = validate_outputs(&out, &input, true);
    let mut art_refs = 0usize;
    for (_, xhtml) in &summary.xhtml {
        if xhtml.contains("images/") && !xhtml.contains("images/cover.png") {
            art_refs += xhtml.matches("images/").count();
        }
    }
    assert_eq!(art_refs, 2, "both art sections should reference the same deduped image");
    assert_eq!(summary.opf_xml.matches("properties=\"cover-image\"").count(), 1);
    assert!(summary.opf_xml.contains(&format!("href=\"images/{}\" media-type=\"image/png\" properties=\"cover-image\"", cover)));
}

#[test]
fn test_inline_figure_order_and_full_page_image_only_page() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    let inline_id = pdf.add_rgb_image(24, 16, make_pattern_image(24, 16).as_raw());
    let plate = RgbImage::from_pixel(30, 40, Rgb([90, 160, 60]));
    let plate_id = pdf.add_rgb_image(30, 40, plate.as_raw());
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "Chapter opening words before any illustration.");
        p.text(50.0, 118.0, 12.0, Font::Helvetica, "A second line establishes the paragraph clearly.");
    });
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "Text before the inline figure in reading order.");
        p.image(inline_id, 180.0, 160.0, 240.0, 160.0);
        p.text(50.0, 370.0, 12.0, Font::Helvetica, "Text after the inline figure in reading order.");
    });
    pdf.add_page(612.0, 792.0, |p| {
        // Full-page image-only page: no text layer at all.
        p.image(plate_id, 60.0, 80.0, 492.0, 632.0);
    });
    pdf.set_outline(outline(&[
        ("Intro", 1),
        ("Inline Figure", 2),
        ("Plate Page", 3),
    ]));
    let tmp = TempDir::new("inline");
    let input = tmp.write("inline.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["images"], 2, "report={}", report);
    assert_eq!(report["image_placements"], 2);
    assert_eq!(report["image_items"], 2);
    assert_eq!(report["sections"], 3);
    let md = read_markdown(&out, &input);
    let before = md.find("Text before the inline figure in reading order.").unwrap();
    let figure = md.find("](images/").unwrap();
    let after = md.find("Text after the inline figure in reading order.").unwrap();
    assert!(before < figure && figure < after, "inline figure out of order:\n{}", md);
    assert_eq!(md.matches("](images/").count(), 2);
    let summary = validate_outputs(&out, &input, false);
    // The third section is driven only by its image item (plus title heading).
    assert_eq!(summary.spine_files.len(), 3);
    let plate_xhtml = &summary.xhtml[&summary.spine_files[2]];
    assert!(
        plate_xhtml.contains("Plate Page") && plate_xhtml.contains("<figure><img"),
        "plate page should be an image figure:\n{}",
        plate_xhtml
    );
    assert!(
        !plate_xhtml.contains("Inline Figure") && !plate_xhtml.contains("Text before"),
        "wrong XHTML chosen"
    );
}

#[test]
fn test_vector_only_figure_rendered_as_png_figure() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "A paragraph introduces the diagram drawn with vectors below.");
        p.fill_rect(190.0, 165.0, 220.0, 150.0, [0.9, 0.95, 1.0]);
        p.stroke_rect(190.0, 165.0, 220.0, 150.0, 2.0, [0.1, 0.1, 0.3]);
        p.line(210.0, 290.0, 390.0, 190.0, 1.5, [0.7, 0.1, 0.1]);
        p.bezier((210.0, 190.0), (250.0, 150.0), (330.0, 300.0), (390.0, 220.0), 1.5, [0.1, 0.4, 0.1]);
        p.circle(300.0, 240.0, 36.0, 2.0, [0.2, 0.2, 0.6]);
        p.text(50.0, 400.0, 12.0, Font::Helvetica, "A paragraph after the diagram closes the section cleanly.");
    });
    pdf.set_outline(outline(&[("Vector Figure", 1)]));
    let tmp = TempDir::new("vector");
    let input = tmp.write("vector.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["formulas"], 0);
    let file_list = report["image_files"].as_array().unwrap();
    assert_eq!(file_list.len(), 1, "report={}", report);
    assert!(file_list[0].as_str().unwrap().contains("vec"), "vector image name: {}", file_list[0]);
    assert_eq!(report["image_items"], 1);
    let img_bytes = std::fs::read(out.join("images").join(file_list[0].as_str().unwrap())).unwrap();
    assert_eq!(&img_bytes[..8], b"\x89PNG\r\n\x1a\n");
    let decoded = decode_png(&img_bytes);
    assert!(decoded.width() >= 100 && decoded.height() >= 80, "rendered crop too small: {}x{}", decoded.width(), decoded.height());
    // Rendered crop must not be a single flat color.
    let first = decoded.get_pixel(0, 0);
    let has_variation = decoded.pixels().any(|px| px != first);
    assert!(has_variation, "rendered vector figure is blank");
    let md = read_markdown(&out, &input);
    let before = md.find("A paragraph introduces the diagram").unwrap();
    let link = md.find("](images/").unwrap();
    let after = md.find("A paragraph after the diagram").unwrap();
    assert!(before < link && link < after, "vector figure not placed in reading order:\n{}", md);
    validate_outputs(&out, &input, false);
}

#[test]
fn test_figure_caption_is_associated_not_duplicated() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    let img_id = pdf.add_rgb_image(24, 16, make_pattern_image(24, 16).as_raw());
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 90.0, 12.0, Font::Helvetica, "This paragraph introduces a captioned figure.");
        p.image(img_id, 180.0, 150.0, 220.0, 146.0);
        p.text(190.0, 330.0, 11.0, Font::Helvetica, "Figure 3: A labeled diagram of the system.");
        p.text(50.0, 390.0, 12.0, Font::Helvetica, "The paragraph after the caption continues the discussion.");
    });
    pdf.set_outline(outline(&[("Caption Chapter", 1)]));
    let tmp = TempDir::new("caption");
    let input = tmp.write("caption.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["image_items"], 1);
    let md = read_markdown(&out, &input);
    assert_eq!(
        md.matches("Figure 3: A labeled diagram of the system.").count(),
        1,
        "caption duplicated or lost in Markdown:\n{}",
        md
    );
    let summary = validate_outputs(&out, &input, true);
    let all = summary.all_xhtml();
    assert!(
        all.contains("<figcaption>Figure 3: A labeled diagram of the system.</figcaption>"),
        "figure caption not in figcaption:\n{}",
        all
    );
    assert!(
        all.contains("alt=\"Figure 3: A labeled diagram of the system.\""),
        "figure caption should also label the image"
    );
    assert!(
        !all.contains("<p>Figure 3: A labeled diagram"),
        "caption leaked as a body paragraph"
    );
}

#[test]
fn test_ruled_table_xhtml_markdown_and_cells_not_duplicated() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 90.0, 12.0, Font::Helvetica, "The table below summarizes regional sales figures.");
        // Ruled grid.
        for y in [130.0, 158.0, 184.0, 210.0, 236.0] {
            p.line(55.0, y, 555.0, y, 0.8, [0.0, 0.0, 0.0]);
        }
        for x in [55.0, 185.0, 305.0, 425.0, 555.0] {
            p.line(x, 130.0, x, 236.0, 0.8, [0.0, 0.0, 0.0]);
        }
        let headers = ["Region", "Q1", "Q2", "Total"];
        let cols = [65.0, 195.0, 315.0, 435.0];
        for (i, h) in headers.iter().enumerate() {
            p.text(cols[i], 150.0, 11.0, Font::HelveticaBold, *h);
        }
        let rows = [
            ["North", "10", "20", "30"],
            ["South", "15", "25", "40"],
            ["East", "12", "18", "30"],
        ];
        for (ri, row) in rows.iter().enumerate() {
            for (ci, cell) in row.iter().enumerate() {
                p.text(cols[ci], 176.0 + ri as f32 * 26.0, 11.0, Font::Helvetica, *cell);
            }
        }
        p.text(65.0, 262.0, 11.0, Font::Helvetica, "Table 2: Regional Sales");
    });
    pdf.set_outline(outline(&[("Ruled Table", 1)]));
    let tmp = TempDir::new("table");
    let input = tmp.write("table.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["tables"], 1, "report={}", report);
    let md = read_markdown(&out, &input);
    assert!(md.contains("| Region | Q1 | Q2 | Total |"), "md={}", md);
    assert!(md.contains("| --- | --- | --- | --- |"), "md={}", md);
    assert!(md.contains("| North | 10 | 20 | 30 |"), "md={}", md);
    assert!(md.contains("| South | 15 | 25 | 40 |"), "md={}", md);
    assert!(md.contains("| East | 12 | 18 | 30 |"), "md={}", md);
    assert!(md.contains("Table 2: Regional Sales"), "table caption missing in markdown:\n{}", md);
    assert!(!md.contains("North 10 20"), "cells leaked as prose:\n{}", md);
    assert!(!md.contains("\nNorth\n"), "cell leaked as paragraph:\n{}", md);
    let summary = validate_outputs(&out, &input, false);
    let all = summary.all_xhtml();
    assert!(all.contains("<table>"));
    assert!(all.contains("<caption>Table 2: Regional Sales</caption>"), "xhtml:\n{}\nmd:\n{}\nreport={}", all, md, report);
    assert!(all.contains("<thead>") && all.contains("</thead>"), "xhtml:\n{}", all);
    assert!(all.contains("<th>Region</th>"), "xhtml:\n{}", all);
    assert!(all.contains("<th>Total</th>"), "xhtml:\n{}", all);
    assert!(all.contains("<tbody>") && all.contains("<td>North</td>") && all.contains("<td>30</td>"), "xhtml:\n{}", all);
    assert!(!all.contains("<p>North</p>"));
}

#[test]
fn test_table_like_prose_not_misdetected_as_table() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 80.0, 12.0, Font::Helvetica, "The page below lays out ordinary prose in two narrow columns.");
        for i in 0..3 {
            p.text(
                50.0,
                130.0 + i as f32 * 20.0,
                12.0,
                Font::Helvetica,
                format!("Left prose line {} has several ordinary words", i + 1),
            );
            p.text(
                320.0,
                130.0 + i as f32 * 20.0,
                12.0,
                Font::Helvetica,
                format!("Right prose line {} also has ordinary words", i + 1),
            );
        }
    });
    pdf.set_outline(outline(&[("Prose Columns", 1)]));
    let tmp = TempDir::new("prose");
    let input = tmp.write("prose.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["tables"], 0, "ordinary column prose misdetected: {}", report);
    let md = read_markdown(&out, &input);
    assert!(md.contains("Left prose line 1 has several ordinary words"), "md={}", md);
    assert!(md.contains("Right prose line 3 also has ordinary words"), "md={}", md);
    assert!(!md.contains("| "), "prose rendered as table:\n{}", md);
    validate_outputs(&out, &input, false);
}

#[test]
fn test_display_formula_rendered_and_inline_symbols_preserved() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "Body prose introduces the calculation and keeps many ordinary words here.");
        p.text(50.0, 118.0, 12.0, Font::Helvetica, "The inline ratio π with α and β must remain part of this paragraph.");
        p.text(50.0, 136.0, 12.0, Font::Helvetica, "More body prose establishes that twelve point type is the dominant size.");
        p.text(190.0, 230.0, 16.0, Font::Symbol, "Σ ξ = 5");
        p.text(190.0, 258.0, 16.0, Font::Symbol, "∫ π dx = 2");
        p.text(50.0, 340.0, 12.0, Font::Helvetica, "The explanation after the displayed formula resumes in normal prose.");
    });
    pdf.set_outline(outline(&[("Formula Chapter", 1)]));
    let tmp = TempDir::new("formula");
    let input = tmp.write("formula.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["formulas"], 1, "report={}", report);
    assert_eq!(report["image_items"], 0);
    let md = read_markdown(&out, &input);
    assert!(
        md.contains("The inline ratio π with α and β must remain part of this paragraph."),
        "inline math symbols lost:\n{}",
        md
    );
    assert!(
        md.contains("](images/p001-formula0.png)"),
        "display formula image link missing:\n{}",
        md
    );
    let summary = validate_outputs(&out, &input, false);
    let all = summary.all_xhtml();
    assert!(all.contains("class=\"formula\""), "formula figure missing:\n{}", all);
    let formula_name = report["image_files"][0].as_str().unwrap();
    let bytes = std::fs::read(out.join("images").join(formula_name)).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let decoded = decode_png(&bytes);
    assert!(decoded.width() > 10 && decoded.height() > 10);
    assert!(!md.contains("Σ ξ = 5\n\n∫"), "formula glyphs leaked as body paragraphs");
}
