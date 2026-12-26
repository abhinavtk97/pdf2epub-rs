mod support;

use roxmltree::Document as XmlDoc;
use support::harness::{convert_ok, read_markdown, TempDir};
use support::pdf::{Font, OutlineEntry, PdfBuilder};
use support::validate::validate_outputs;

fn parse_xml(text: &str) -> XmlDoc<'_> {
    XmlDoc::parse_with_options(
        text,
        roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    )
    .expect("well-formed XML")
}

fn nav_link_depth(nav_xhtml: &str) -> Vec<(String, usize)> {
    let doc = parse_xml(nav_xhtml);
    let mut out = Vec::new();
    for a in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "a") {
        let label = a.text().unwrap_or("").trim().to_string();
        let depth = a
            .ancestors()
            .filter(|n| n.is_element() && n.tag_name().name() == "ol")
            .count();
        out.push((label, depth));
    }
    out
}

fn ncx_navpoints(ncx_xml: &str) -> Vec<(String, usize)> {
    let doc = parse_xml(ncx_xml);
    let mut out = Vec::new();
    for np in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "navPoint") {
        let label = np
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "text")
            .and_then(|n| n.text())
            .unwrap_or("")
            .trim()
            .to_string();
        let depth = np
            .ancestors()
            .filter(|n| n.is_element() && n.tag_name().name() == "navPoint")
            .count();
        out.push((label, depth));
    }
    out
}

#[test]
fn test_outline_hierarchy_three_plus_levels_in_nav_and_ncx() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    let pages = [
        "Opening part body text lives on the first page.",
        "Chapter body text lives on the second page.",
        "Section body text lives on the third page.",
        "Subsection body text lives on the fourth page.",
    ];
    for text in pages {
        pdf.add_page(612.0, 792.0, |p| {
            p.text(50.0, 110.0, 12.0, Font::Helvetica, text);
        });
    }
    pdf.set_outline(vec![
        OutlineEntry::new(1, "Part One", 1),
        OutlineEntry::new(2, "Chapter One", 2),
        OutlineEntry::new(3, "Section One", 3),
        OutlineEntry::new(4, "Subsection One", 4),
    ]);
    let tmp = TempDir::new("hier");
    let input = tmp.write("hierarchy.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["outline_entries"], 4);
    assert_eq!(report["sections"], 4);
    let summary = validate_outputs(&out, &input, false);
    let nav = nav_link_depth(&summary.nav_xhtml);
    assert_eq!(
        nav,
        vec![
            ("Part One".to_string(), 1),
            ("Chapter One".to_string(), 2),
            ("Section One".to_string(), 3),
            ("Subsection One".to_string(), 4),
        ]
    );
    assert_eq!(
        ncx_navpoints(&summary.ncx_xml),
        vec![
            ("Part One".to_string(), 1),
            ("Chapter One".to_string(), 2),
            ("Section One".to_string(), 3),
            ("Subsection One".to_string(), 4),
        ]
    );
    assert_eq!(summary.nav_xhtml.matches("<ol>").count(), 4, "nav should nest four ol levels");
    assert!(summary.ncx_xml.contains("name=\"dtb:depth\" content=\"4\""));
    assert_eq!(summary.ncx_targets.len(), 4);
    let md = read_markdown(&out, &input);
    for text in pages {
        assert!(md.contains(text), "missing page text: {}", text);
    }
}

#[test]
fn test_outline_entries_sharing_page_and_empty_sections() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    for (i, text) in [
        "Alpha page has this unique text.",
        "Beta page has this unique text.",
        "Gamma page has this unique text.",
    ]
    .iter()
    .enumerate() {
        pdf.add_page(612.0, 792.0, |p| {
            p.text(50.0, 110.0, 12.0, Font::Helvetica, format!("{} page index {}", text, i));
        });
    }
    pdf.set_outline(vec![
        OutlineEntry::new(1, "Part One", 1),
        OutlineEntry::new(2, "Chapter A", 1),
        OutlineEntry::new(2, "Chapter B", 2),
        OutlineEntry::new(2, "Chapter C", 3),
        OutlineEntry::new(2, "Appendix Note", 3),
    ]);
    let tmp = TempDir::new("shared");
    let input = tmp.write("shared.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["outline_entries"], 5);
    assert_eq!(report["sections"], 3, "shared-page entries should not duplicate content sections");
    let summary = validate_outputs(&out, &input, false);
    assert_eq!(summary.spine_files, vec!["sec001.xhtml", "sec002.xhtml", "sec003.xhtml"]);
    assert_eq!(summary.nav_links.len(), 5, "all outline entries remain in nav");
    let nav_sec1 = summary.nav_links.iter().filter(|h| h.as_str() == "sec001.xhtml").count();
    let nav_sec2 = summary.nav_links.iter().filter(|h| h.as_str() == "sec002.xhtml").count();
    let nav_sec3 = summary.nav_links.iter().filter(|h| h.as_str() == "sec003.xhtml").count();
    assert_eq!((nav_sec1, nav_sec2, nav_sec3), (2, 1, 2));
    assert!(summary.nav_xhtml.contains("<a href=\"sec001.xhtml\">Part One</a>"));
    assert!(summary.nav_xhtml.contains("<a href=\"sec003.xhtml\">Appendix Note</a>"));
    let md = read_markdown(&out, &input);
    assert_eq!(md.matches("Alpha page has this unique text.").count(), 1);
    assert_eq!(md.matches("Gamma page has this unique text.").count(), 1);
}

#[test]
fn test_no_outline_falls_back_to_single_section_named_from_input_stem() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 110.0, 12.0, Font::Helvetica, "First page in an outline-less document has body text.");
    });
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 110.0, 12.0, Font::Helvetica, "Second page continues the very same section.");
    });
    let tmp = TempDir::new("nooutline");
    let input = tmp.write("field_notes.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["outline_entries"], 0);
    assert_eq!(report["sections"], 1);
    assert_eq!(report["title"], "field_notes");
    let md = read_markdown(&out, &input);
    assert!(md.starts_with("# field_notes\n"), "md={}", md);
    assert!(md.contains("First page in an outline-less document has body text."));
    assert!(md.contains("Second page continues the very same section."));
    validate_outputs(&out, &input, false);
}

#[test]
fn test_contents_sections_skipped_by_default_and_kept_with_flag() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 14.0, Font::HelveticaBold, "Contents");
        p.text(50.0, 140.0, 12.0, Font::Helvetica, "Chapter One overview line");
    });
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 14.0, Font::HelveticaBold, "Table of Contents");
        p.text(50.0, 140.0, 12.0, Font::Helvetica, "Chapter Two detail line");
    });
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 110.0, 12.0, Font::Helvetica, "Chapter one proper body paragraph text.");
    });
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 110.0, 12.0, Font::Helvetica, "Chapter two proper body paragraph text.");
    });
    pdf.set_outline(vec![
        OutlineEntry::new(1, "Contents", 1),
        OutlineEntry::new(1, "Table of Contents", 2),
        OutlineEntry::new(1, "Chapter One", 3),
        OutlineEntry::new(1, "Chapter Two", 4),
    ]);
    let tmp = TempDir::new("contents");
    let input = tmp.write("contents.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["sections"], 2);
    let skipped = report["skipped_sections"].as_array().unwrap();
    assert_eq!(skipped.len(), 2, "report={}", report);
    assert_eq!(skipped[0]["title"], "Contents");
    assert_eq!(skipped[1]["title"], "Table of Contents");
    let md = read_markdown(&out, &input);
    assert!(!md.contains("# Contents"), "Contents heading kept by default:\n{}", md);
    assert!(!md.contains("# Table of Contents"), "TOC heading kept by default:\n{}", md);
    assert!(!md.contains("Chapter One overview line"), "Contents page text leaked");
    assert!(!md.contains("Chapter Two detail line"), "TOC page text leaked");
    assert!(md.contains("Chapter one proper body paragraph text."));
    let summary = validate_outputs(&out, &input, false);
    assert!(!summary.nav_xhtml.contains(">Contents</a>"));
    assert!(!summary.nav_xhtml.contains(">Table of Contents</a>"));
    assert_eq!(summary.spine_files.len(), 2);

    let out2 = tmp.join("out_keep");
    let report2 = convert_ok(&lib, &input, &out2, &["--keep-contents"]);
    assert_eq!(report2["sections"], 4);
    assert_eq!(report2["skipped_sections"].as_array().unwrap().len(), 0);
    let md2 = read_markdown(&out2, &input);
    assert!(md2.contains("# Contents"), "keep-contents md:\n{}", md2);
    assert!(md2.contains("# Table of Contents"), "keep-contents md:\n{}", md2);
    assert!(md2.contains("Chapter One overview line"));
    assert!(md2.find("# Contents").unwrap() < md2.find("# Chapter One").unwrap());
    let summary2 = validate_outputs(&out2, &input, false);
    assert!(summary2.nav_xhtml.contains(">Contents</a>"));
    assert!(summary2.nav_xhtml.contains(">Table of Contents</a>"));
    assert_eq!(summary2.spine_files.len(), 4);
}

#[test]
fn test_outline_title_deduplicates_in_page_heading_and_skips_byline() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 84.0, 20.0, Font::HelveticaBold, "Chapter One");
        p.text(50.0, 112.0, 11.0, Font::Helvetica, "by Jane Writer");
        p.text(50.0, 150.0, 12.0, Font::Helvetica, "The chapter opens with ordinary body prose here.");
        p.text(50.0, 168.0, 12.0, Font::Helvetica, "Its second line continues on the same paragraph.");
    });
    pdf.set_outline(vec![OutlineEntry::new(1, "Chapter One", 1)]);
    let tmp = TempDir::new("dedupe_heading");
    let input = tmp.write("dedupe_heading.pdf", &pdf.finish());
    let out = tmp.join("out");
    convert_ok(&lib, &input, &out, &[]);
    let md = read_markdown(&out, &input);
    assert_eq!(md.matches("Chapter One").count(), 1, "in-page heading duplicated:\n{}", md);
    assert!(md.starts_with("# Chapter One\n"), "md={}", md);
    assert!(md.contains("The chapter opens with ordinary body prose here."));
    assert!(!md.contains("by Jane Writer"), "byline after heading should be skipped:\n{}", md);
    assert!(!md.contains("## Chapter One"), "in-page heading was emitted separately");
    validate_outputs(&out, &input, false);
}

#[test]
fn test_metadata_from_pdf_info_and_cli_overrides_and_stem_fallback() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.metadata("Info Dict Title", "Info Dict Author");
    pdf.set_info("CreationDate", "D:20240102030405Z");
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 110.0, 12.0, Font::Helvetica, "Metadata test body content lives here.");
    });
    let tmp = TempDir::new("metadata");
    let input = tmp.write("metadata_doc.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["title"], "Info Dict Title");
    assert_eq!(report["author"], "Info Dict Author");
    assert_eq!(report["language"], "en");
    let summary = validate_outputs(&out, &input, false);
    assert!(summary.opf_xml.contains("<dc:title>Info Dict Title</dc:title>"));
    assert!(summary.opf_xml.contains("<dc:creator>Info Dict Author</dc:creator>"));
    assert!(summary.opf_xml.contains("<dc:language>en</dc:language>"));
    assert!(
        summary.opf_xml.contains("<meta property=\"dcterms:modified\">2024-01-02T03:04:05Z</meta>"),
        "creation date not normalized: {}",
        summary.opf_xml
    );

    let out_override = tmp.join("out_override");
    let report_override = convert_ok(
        &lib,
        &input,
        &out_override,
        &["--title", "Command Line Title", "--author", "Command Line Author", "--language", "fr"],
    );
    assert_eq!(report_override["title"], "Command Line Title");
    assert_eq!(report_override["author"], "Command Line Author");
    assert_eq!(report_override["language"], "fr");
    let summary_override = validate_outputs(&out_override, &input, false);
    assert!(summary_override.opf_xml.contains("<dc:title>Command Line Title</dc:title>"));
    assert!(summary_override.opf_xml.contains("<dc:creator>Command Line Author</dc:creator>"));
    assert!(summary_override.opf_xml.contains("<dc:language>fr</dc:language>"));
    assert!(summary_override
        .xhtml
        .values()
        .all(|x| x.contains("xml:lang=\"fr\"") && x.contains("lang=\"fr\"")));

    // No metadata at all: title falls back to the input stem.
    let mut bare = PdfBuilder::new();
    bare.add_page(612.0, 792.0, |p| {
        p.text(50.0, 110.0, 12.0, Font::Helvetica, "A document without any metadata dictionary.");
    });
    let input_bare = tmp.write("stem_fallback_name.pdf", &bare.finish());
    let out_bare = tmp.join("out_bare");
    let report_bare = convert_ok(&lib, &input_bare, &out_bare, &[]);
    assert_eq!(report_bare["title"], "stem_fallback_name");
    assert_eq!(report_bare["author"], "");
    assert_eq!(report_bare["language"], "en");
    validate_outputs(&out_bare, &input_bare, false);
}
