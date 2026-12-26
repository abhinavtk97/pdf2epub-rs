mod support;

use std::time::Instant;
use support::crypto::{encrypted_rc4_pdf, md5, rc4};
use support::harness::{
    convert_err, convert_ok, read_markdown, run_pdf, run_raw, TempDir,
};
use support::pdf::{Font, OutlineEntry, PdfBuilder};
use support::validate::{validate_markdown, validate_outputs, validate_report};

fn simple_pdf() -> Vec<u8> {
    let mut pdf = PdfBuilder::new();
    pdf.metadata("CLI Sample", "CLI Author");
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "A clean first page with plenty of readable text for the CLI test.");
        p.text(50.0, 118.0, 12.0, Font::Helvetica, "A second line completes the simple sample paragraph.");
    });
    pdf.set_outline(vec![OutlineEntry::new(1, "Sample Chapter", 1)]);
    pdf.finish()
}

#[test]
fn test_cli_help_usage_errors_and_conflicting_modes() {
    let tmp = TempDir::new("cli_help");
    let help = run_raw(tmp.path(), &["--help"]);
    assert!(help.status.success(), "help should exit zero: {:?}", help.status);
    let stdout = String::from_utf8_lossy(&help.stdout);
    assert!(stdout.contains("Usage: pdf2epub-rs INPUT.pdf OUTPUT_DIR"), "stdout={}", stdout);
    for opt in [
        "--title", "--author", "--language", "--markdown-only", "--epub-only",
        "--keep-contents", "--max-pages", "--start-page", "--pdfium-lib",
        "--ai-fallback", "--ai-command", "--ai-backend", "--fallback-dpi",
    ] {
        assert!(stdout.contains(opt), "help missing {}", opt);
    }
    assert!(help.stderr.is_empty(), "help should not write errors: {}", String::from_utf8_lossy(&help.stderr));

    let no_args = run_raw(tmp.path(), &[]);
    assert!(!no_args.status.success(), "no arguments should fail");
    assert!(String::from_utf8_lossy(&no_args.stdout).contains("Usage: pdf2epub-rs"));

    let bad_opt = run_raw(tmp.path(), &["in.pdf", "out-dir", "--not-a-real-option"]);
    assert!(!bad_opt.status.success());
    let bad_err = String::from_utf8_lossy(&bad_opt.stderr);
    assert!(bad_err.contains("Unknown option: --not-a-real-option"), "stderr={}", bad_err);
    assert!(!String::from_utf8_lossy(&bad_opt.stdout).contains("Converted"));

    let conflict = run_raw(
        tmp.path(),
        &["in.pdf", "out-dir", "--markdown-only", "--epub-only"],
    );
    assert!(!conflict.status.success());
    let conflict_err = String::from_utf8_lossy(&conflict.stderr);
    assert!(
        conflict_err.contains("--markdown-only and --epub-only cannot be combined"),
        "stderr={}",
        conflict_err
    );
}

#[test]
fn test_missing_nonpdf_truncated_and_corrupt_inputs_fail_cleanly() {
    let lib = pdfium_or_skip!();
    let tmp = TempDir::new("bad_inputs");

    // Missing input file.
    let missing = tmp.join("does_not_exist.pdf");
    let out_missing = tmp.join("out_missing");
    let r1 = run_pdf(&lib, &missing, &out_missing, &[]);
    assert!(!r1.status.success());
    let e1 = String::from_utf8_lossy(&r1.stderr);
    assert!(e1.contains("Input PDF does not exist"), "stderr={}", e1);
    assert!(!String::from_utf8_lossy(&r1.stdout).contains("Converted"));
    assert!(!out_missing.join("conversion-report.json").exists());

    // Non-PDF extension.
    let txt = tmp.write("notes.txt", b"just some plain text, not a pdf");
    let out_txt = tmp.join("out_txt");
    let r2 = run_pdf(&lib, &txt, &out_txt, &[]);
    assert!(!r2.status.success());
    let e2 = String::from_utf8_lossy(&r2.stderr);
    assert!(e2.contains("Input must be a PDF file"), "stderr={}", e2);
    assert!(!String::from_utf8_lossy(&r2.stdout).contains("Converted"));
    assert!(!out_txt.join("conversion-report.json").exists());

    // Corrupt .pdf bytes.
    let corrupt = tmp.write("corrupt.pdf", b"this is definitely not a valid PDF document\n");
    let out_corrupt = tmp.join("out_corrupt");
    let r3 = run_pdf(&lib, &corrupt, &out_corrupt, &[]);
    assert!(!r3.status.success());
    let e3 = String::from_utf8_lossy(&r3.stderr);
    assert!(e3.contains("Failed to open PDF"), "stderr={}", e3);
    assert!(e3.contains("corrupt.pdf"), "stderr should name the input: {}", e3);
    assert!(!String::from_utf8_lossy(&r3.stdout).contains("Converted"));
    assert!(!out_corrupt.join("conversion-report.json").exists());

    // Truncated valid PDF (cut off before xref/objects finish).
    let good = simple_pdf();
    let cut = good.len() / 2;
    let truncated = tmp.write("truncated.pdf", &good[..cut]);
    let out_trunc = tmp.join("out_trunc");
    let r4 = run_pdf(&lib, &truncated, &out_trunc, &[]);
    assert!(!r4.status.success(), "truncated PDF should fail");
    let e4 = String::from_utf8_lossy(&r4.stderr);
    assert!(e4.contains("Failed to open PDF"), "stderr={}", e4);
    assert!(!String::from_utf8_lossy(&r4.stdout).contains("Converted"));
    assert!(!out_trunc.join("conversion-report.json").exists());
}

#[test]
fn test_missing_or_invalid_explicit_pdfium_library_gives_clear_error() {
    let tmp = TempDir::new("bad_lib");
    let input = tmp.write("sample.pdf", &simple_pdf());
    let missing_lib = tmp.join("no_such_libpdfium.so");
    let out = tmp.join("out");
    let r = run_raw(
        tmp.path(),
        &[
            input.to_str().unwrap(),
            out.to_str().unwrap(),
            "--pdfium-lib",
            missing_lib.to_str().unwrap(),
        ],
    );
    assert!(!r.status.success(), "missing explicit pdfium lib must fail");
    let stderr = String::from_utf8_lossy(&r.stderr);
    assert!(
        stderr.contains("PDFium library not found at --pdfium-lib path"),
        "stderr={}",
        stderr
    );
    assert!(!String::from_utf8_lossy(&r.stdout).contains("Converted"));
    assert!(!out.join("conversion-report.json").exists());

    let bogus_lib = tmp.write("bogus_libpdfium.so", b"not an ELF shared object");
    let out2 = tmp.join("out2");
    let r2 = run_raw(
        tmp.path(),
        &[
            input.to_str().unwrap(),
            out2.to_str().unwrap(),
            "--pdfium-lib",
            bogus_lib.to_str().unwrap(),
        ],
    );
    assert!(!r2.status.success(), "invalid explicit pdfium lib must fail");
    let stderr2 = String::from_utf8_lossy(&r2.stderr);
    assert!(stderr2.contains("Failed to bind libpdfium"), "stderr={}", stderr2);
    assert!(!String::from_utf8_lossy(&r2.stdout).contains("Converted"));
    assert!(!out2.join("conversion-report.json").exists());
}

#[test]
fn test_markdown_only_and_epub_only_outputs_and_markdown_links() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.metadata("Mode Sample", "Mode Author");
    let img = pdf.add_rgb_image(8, 8, &[220u8, 30, 30].repeat(64));
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "First page text introduces a linked figure page below.");
    });
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "Second page body text appears next to an illustration.");
        p.image(img, 180.0, 150.0, 160.0, 160.0);
    });
    pdf.set_outline(vec![OutlineEntry::new(1, "Mode Chapter", 1)]);
    let tmp = TempDir::new("modes");
    let input = tmp.write("mode_sample.pdf", &pdf.finish());

    let out_md = tmp.join("out_md");
    let report_md = convert_ok(&lib, &input, &out_md, &["--markdown-only"]);
    assert!(report_md["epub"].is_null(), "report={}", report_md);
    assert_eq!(report_md["markdown"], "mode_sample.md");
    assert!(out_md.join("mode_sample.md").is_file());
    assert!(!out_md.join("mode_sample.epub").exists());
    validate_report(&out_md, &input);
    let links = validate_markdown(&out_md, &input, &report_md);
    assert_eq!(links.len(), 1);
    assert!(out_md.join(&links[0]).is_file());

    let out_epub = tmp.join("out_epub");
    let report_epub = convert_ok(&lib, &input, &out_epub, &["--epub-only"]);
    assert!(report_epub["markdown"].is_null(), "report={}", report_epub);
    assert_eq!(report_epub["epub"], "mode_sample.epub");
    assert!(out_epub.join("mode_sample.epub").is_file());
    assert!(!out_epub.join("mode_sample.md").exists());
    validate_outputs(&out_epub, &input, false);
}

#[test]
fn test_start_page_and_max_pages_window() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    for i in 1..=4 {
        pdf.add_page(612.0, 792.0, |p| {
            p.text(50.0, 100.0, 12.0, Font::Helvetica, format!("PAGE_{} unique body text for windowing test.", i));
            p.text(50.0, 118.0, 12.0, Font::Helvetica, format!("MORE_{} second line keeps paragraph real.", i));
        });
    }
    pdf.set_outline(vec![
        OutlineEntry::new(1, "Chapter One", 1),
        OutlineEntry::new(1, "Chapter Two", 2),
        OutlineEntry::new(1, "Chapter Three", 3),
        OutlineEntry::new(1, "Chapter Four", 4),
    ]);
    let tmp = TempDir::new("window");
    let input = tmp.write("window.pdf", &pdf.finish());

    let out = tmp.join("out_window");
    let report = convert_ok(&lib, &input, &out, &["--start-page", "2", "--max-pages", "2"]);
    assert_eq!(report["pages"], 2, "report={}", report);
    assert_eq!(report["total_pdf_pages"], 4);
    assert_eq!(report["sections"], 2);
    let md = read_markdown(&out, &input);
    assert!(md.contains("PAGE_2") && md.contains("PAGE_3"), "md={}", md);
    assert!(!md.contains("PAGE_1"), "page before start leaked:\n{}", md);
    assert!(!md.contains("PAGE_4"), "page after window leaked:\n{}", md);
    assert!(md.contains("# Chapter Two") && md.contains("# Chapter Three"));
    validate_outputs(&out, &input, false);

    let out_one = tmp.join("out_one");
    let report_one = convert_ok(&lib, &input, &out_one, &["--max-pages", "1"]);
    assert_eq!(report_one["pages"], 1);
    assert_eq!(report_one["sections"], 1);
    let md_one = read_markdown(&out_one, &input);
    assert!(md_one.contains("PAGE_1") && !md_one.contains("PAGE_2"), "md={}", md_one);
    validate_outputs(&out_one, &input, false);

    let out_tail = tmp.join("out_tail");
    let report_tail = convert_ok(&lib, &input, &out_tail, &["--start-page", "3", "--max-pages", "9"]);
    assert_eq!(report_tail["pages"], 2, "window should clamp at document end: {}", report_tail);
    let md_tail = read_markdown(&out_tail, &input);
    assert!(md_tail.contains("PAGE_3") && md_tail.contains("PAGE_4"));
    assert!(!md_tail.contains("PAGE_2"));
    validate_outputs(&out_tail, &input, false);
}

#[test]
fn test_empty_page_is_handled_and_single_blank_page_is_valid() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "Page one before a completely blank page.");
    });
    pdf.add_page(612.0, 792.0, |_p| {});
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "Page three after the blank page still appears.");
    });
    pdf.set_outline(vec![OutlineEntry::new(1, "Blank Page Chapter", 1)]);
    let tmp = TempDir::new("empty");
    let input = tmp.write("blank_inside.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["pages"], 3);
    let md = read_markdown(&out, &input);
    assert!(md.contains("Page one before a completely blank page."), "md={}", md);
    assert!(md.contains("Page three after the blank page still appears."), "md={}", md);
    validate_outputs(&out, &input, false);

    let mut single = PdfBuilder::new();
    single.add_page(612.0, 792.0, |_p| {});
    let input_single = tmp.write("blank_only.pdf", &single.finish());
    let out_single = tmp.join("out_single");
    let report_single = convert_ok(&lib, &input_single, &out_single, &[]);
    assert_eq!(report_single["pages"], 1);
    assert_eq!(report_single["total_pdf_pages"], 1);
    // A single blank page is rendered as a page image; because it is on page
    // one the converter marks it as the cover image as well.
    validate_outputs(&out_single, &input_single, true);
}

#[test]
fn test_encrypted_rc4_40_pdf_rejected_cleanly() {
    // Sanity-check the test crypto helpers against known vectors.
    let digest = md5(b"abc");
    let digest_hex: String = digest.iter().map(|b| format!("{:02x}", b)).collect();
    assert_eq!(digest_hex, "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(
        rc4(b"Key", b"Plaintext"),
        vec![0xBB, 0xF3, 0x16, 0xE8, 0xD9, 0x40, 0xAF, 0x0A, 0xD3]
    );

    let lib = pdfium_or_skip!();
    let tmp = TempDir::new("encrypted");
    let pdf_bytes = encrypted_rc4_pdf("secret-user", "secret-owner");
    let input = tmp.write("locked.pdf", &pdf_bytes);
    let out = tmp.join("out");
    let result = convert_err(&lib, &input, &out, &[]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("Failed to open PDF"), "stderr={}", stderr);
    assert!(
        stderr.to_lowercase().contains("password"),
        "expected a clear password error for encrypted input, got: {}",
        stderr
    );
    assert!(!String::from_utf8_lossy(&result.stdout).contains("Converted"));
    assert!(!out.join("conversion-report.json").exists(), "no report on rejected encrypted input");
}

#[test]
fn test_large_synthetic_pdf_converts_within_generous_time_bound() {
    let lib = pdfium_or_skip!();
    let page_count = 200usize;
    let mut pdf = PdfBuilder::new();
    pdf.metadata("Scale Test Book", "Scale Author");
    for page in 1..=page_count {
        pdf.add_page(612.0, 792.0, |p| {
            p.text(50.0, 100.0, 12.0, Font::Helvetica, format!("SCALE_PAGE_{:04} opening line of the synthetic book.", page));
            p.text(50.0, 118.0, 12.0, Font::Helvetica, "This second line continues the carefully generated paragraph.");
            p.text(50.0, 136.0, 12.0, Font::Helvetica, "A third line adds a few more words to keep layout realistic.");
        });
    }
    let mut outline = Vec::new();
    for (i, page) in (1..=page_count).step_by(25).enumerate() {
        outline.push(OutlineEntry::new(1, format!("Scale Part {}", i + 1), page));
    }
    pdf.set_outline(outline);
    let tmp = TempDir::new("scale");
    let input = tmp.write("scale_book.pdf", &pdf.finish());
    let out = tmp.join("out");

    let started = Instant::now();
    let report = convert_ok(&lib, &input, &out, &[]);
    let elapsed = started.elapsed().as_secs_f64();
    assert!(
        elapsed < 30.0,
        "200-page conversion took {:.2}s (generous bound is 30s)",
        elapsed
    );
    assert_eq!(report["pages"], page_count as u64);
    assert_eq!(report["total_pdf_pages"], page_count as u64);
    assert_eq!(report["sections"], 8);
    assert!(report["ai_fallback"]["command"].is_null());
    assert_eq!(report["ai_fallback"]["mode"], "auto");
    assert_eq!(report["warnings"].as_array().unwrap().len(), 0);
    let md = read_markdown(&out, &input);
    assert!(md.contains("SCALE_PAGE_0200"), "last page text missing");
    assert!(md.contains("# Scale Part 8"), "last section heading missing");
    validate_outputs(&out, &input, false);
}
