mod support;

use support::harness::{convert_ok, read_markdown, TempDir};
use support::pdf::{Font, OutlineEntry, PdfBuilder};
use support::validate::validate_outputs;

fn add_textless_vector_page(pdf: &mut PdfBuilder) {
    pdf.add_page(612.0, 792.0, |p| {
        p.fill_rect(120.0, 140.0, 340.0, 260.0, [0.92, 0.94, 1.0]);
        p.stroke_rect(120.0, 140.0, 340.0, 260.0, 2.0, [0.1, 0.1, 0.4]);
        p.circle(290.0, 270.0, 55.0, 2.0, [0.7, 0.1, 0.1]);
        p.line(150.0, 350.0, 430.0, 200.0, 1.5, [0.1, 0.4, 0.1]);
    });
}

fn clean_text_page(pdf: &mut PdfBuilder, label: &str) {
    pdf.add_page(612.0, 792.0, |p| {
        p.text(
            50.0,
            100.0,
            12.0,
            Font::Helvetica,
            format!("{} has a full text layer with plenty of ordinary words for extraction.", label),
        );
        p.text(
            50.0,
            120.0,
            12.0,
            Font::Helvetica,
            format!("{} continues on a second line so automatic fallback stays inactive.", label),
        );
    });
}

fn write_ocr_script(tmp: &TempDir, marker: &std::path::Path) -> std::path::PathBuf {
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$3\" >> '{}'\n{{\n  printf '# Recovered Heading\\n\\n'\n  printf 'Text recovered from page %s.\\n' \"$3\"\n}} > \"$2\"\n",
        marker.display()
    );
    tmp.write("fake_ocr.sh", script.as_bytes())
}

fn log_calls(marker: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(marker)
        .unwrap_or_default()
        .lines()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

#[test]
fn test_textless_page_auto_without_command_embeds_page_image() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    clean_text_page(&mut pdf, "First page");
    add_textless_vector_page(&mut pdf);
    pdf.set_outline(vec![OutlineEntry::new(1, "Fallback Chapter", 1)]);
    let tmp = TempDir::new("ai_default");
    let input = tmp.write("ai_default.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["ai_fallback"]["mode"], "auto");
    assert!(report["ai_fallback"]["command"].is_null());
    assert_eq!(report["images"], 1, "report={}", report);
    assert_eq!(report["image_items"], 1);
    assert_eq!(report["warnings"].as_array().unwrap().len(), 0);
    let md = read_markdown(&out, &input);
    assert!(md.contains("First page has a full text layer"), "md={}", md);
    assert!(md.contains("p002-page"), "textless page should be embedded as an image:\n{}", md);
    validate_outputs(&out, &input, false);
}

#[test]
fn test_ai_fallback_never_does_not_invoke_command_and_still_emits_page() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    clean_text_page(&mut pdf, "Clean page");
    add_textless_vector_page(&mut pdf);
    pdf.set_outline(vec![OutlineEntry::new(1, "Never Chapter", 1)]);
    let tmp = TempDir::new("ai_never");
    let marker = tmp.join("never_calls.txt");
    let script = write_ocr_script(&tmp, &marker);
    let cmd = format!("sh '{}' {{pdf}} {{out}} {{page}}", script.display());
    let input = tmp.write("ai_never.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &["--ai-fallback", "never", "--ai-command", &cmd]);
    assert_eq!(report["ai_fallback"]["mode"], "never");
    assert!(!marker.exists(), "--ai-fallback never invoked the AI command");
    assert_eq!(report["images"], 1, "textless page still needs deterministic fallback image");
    let md = read_markdown(&out, &input);
    assert!(!md.contains("Text recovered from page"), "AI output used despite never mode");
    assert!(md.contains("p002-page"));
    validate_outputs(&out, &input, false);
}

#[test]
fn test_ai_fallback_auto_invokes_command_only_for_textless_page() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    clean_text_page(&mut pdf, "Alpha page");
    add_textless_vector_page(&mut pdf);
    clean_text_page(&mut pdf, "Omega page");
    pdf.set_outline(vec![OutlineEntry::new(1, "Auto Mixed Chapter", 1)]);
    let tmp = TempDir::new("ai_auto");
    let marker = tmp.join("auto_calls.txt");
    let script = write_ocr_script(&tmp, &marker);
    let cmd = format!("sh '{}' {{pdf}} {{out}} {{page}}", script.display());
    let input = tmp.write("ai_auto.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &["--ai-fallback", "auto", "--ai-command", &cmd]);
    assert_eq!(report["ai_fallback"]["mode"], "auto");
    assert_eq!(report["ai_fallback"]["command"], cmd);
    assert_eq!(report["pages"], 3);
    assert_eq!(log_calls(&marker), vec!["2"], "AI should run only for the textless page");
    let md = read_markdown(&out, &input);
    assert!(md.contains("Alpha page has a full text layer"), "clean page text replaced:\n{}", md);
    assert!(md.contains("Omega page has a full text layer"), "clean page text replaced:\n{}", md);
    assert!(md.contains("# Recovered Heading"), "AI markdown missing:\n{}", md);
    assert!(md.contains("Text recovered from page 2."), "AI markdown missing:\n{}", md);
    assert_eq!(md.matches("Text recovered from page").count(), 1);
    assert_eq!(report["images"], 0, "AI page replaces deterministic page image");
    assert_eq!(report["warnings"].as_array().unwrap().len(), 0);
    let summary = validate_outputs(&out, &input, false);
    assert!(summary.all_xhtml().contains("<h1>Recovered Heading</h1>"), "xhtml:\n{}", summary.all_xhtml());
    assert!(summary.all_xhtml().contains("Text recovered from page 2."));
}

#[test]
fn test_ai_fallback_always_invokes_command_for_even_clean_pages() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    clean_text_page(&mut pdf, "First clean page");
    clean_text_page(&mut pdf, "Second clean page");
    pdf.set_outline(vec![OutlineEntry::new(1, "Always Chapter", 1)]);
    let tmp = TempDir::new("ai_always");
    let marker = tmp.join("always_calls.txt");
    let script = write_ocr_script(&tmp, &marker);
    let cmd = format!("sh '{}' {{pdf}} {{out}} {{page}}", script.display());
    let input = tmp.write("ai_always.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &["--ai-fallback", "always", "--ai-command", &cmd]);
    assert_eq!(report["ai_fallback"]["mode"], "always");
    assert_eq!(log_calls(&marker), vec!["1", "2"], "always must run on every page");
    let md = read_markdown(&out, &input);
    assert!(md.contains("Text recovered from page 1."), "md={}", md);
    assert!(md.contains("Text recovered from page 2."), "md={}", md);
    assert!(!md.contains("First clean page"), "clean page text should be replaced by AI output in always mode");
    validate_outputs(&out, &input, false);
}

#[test]
fn test_failing_ai_command_warns_and_falls_back_without_empty_section() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    clean_text_page(&mut pdf, "Healthy page");
    add_textless_vector_page(&mut pdf);
    pdf.set_outline(vec![OutlineEntry::new(1, "Failure Chapter", 1)]);
    let tmp = TempDir::new("ai_fail");
    let script = tmp.write("failing_ai.sh", b"#!/bin/sh\necho 'simulated ocr failure' >&2\nexit 7\n");
    let cmd = format!("sh '{}' {{page}}", script.display());
    let input = tmp.write("ai_fail.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &["--ai-fallback", "auto", "--ai-command", &cmd]);
    let warnings = report["warnings"].as_array().unwrap();
    assert!(!warnings.is_empty(), "failing AI command should produce a warning");
    let joined = warnings.iter().map(|w| w.as_str().unwrap_or("")).collect::<Vec<_>>().join(" | ");
    assert!(
        joined.contains("AI command produced no output") && joined.contains("2"),
        "warning should identify the failed page: {}",
        joined
    );
    assert_eq!(report["images"], 1, "failed AI should still embed deterministic fallback");
    let md = read_markdown(&out, &input);
    assert!(md.contains("Healthy page has a full text layer"), "md={}", md);
    assert!(md.contains("p002-page"), "fallback page image missing after AI failure:\n{}", md);
    let summary = validate_outputs(&out, &input, false);
    assert_eq!(summary.spine_files.len(), 1);
    assert!(summary.all_xhtml().contains("<img"), "section should not be empty after AI failure");
}
