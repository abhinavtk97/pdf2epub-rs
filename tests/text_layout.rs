mod support;

use support::harness::{convert_ok, read_markdown, TempDir};
use support::pdf::{Font, OutlineEntry, PdfBuilder};
use support::validate::validate_outputs;

fn simple_outline(title: &str, page: usize) -> Vec<OutlineEntry> {
    vec![OutlineEntry::new(1, title, page)]
}

#[test]
fn test_indented_paragraphs_and_page_crossing() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "First paragraph begins at the margin");
        p.text(50.0, 118.0, 12.0, Font::Helvetica, "and continues on a flush line.");
        p.text(63.0, 142.0, 12.0, Font::Helvetica, "Indented paragraph opens with an indent");
        p.text(50.0, 160.0, 12.0, Font::Helvetica, "then returns to the margin and keeps going.");
        p.text(63.0, 184.0, 12.0, Font::Helvetica, "Another indented paragraph starts here");
        p.text(50.0, 202.0, 12.0, Font::Helvetica, "and runs to its end.");
        p.text(50.0, 560.0, 12.0, Font::Helvetica, "A paragraph nearing the page bottom");
        p.text(50.0, 578.0, 12.0, Font::Helvetica, "crosses the page boundary without a break.");
    });
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 96.0, 12.0, Font::Helvetica, "The continuation arrives on the next page.");
    });
    pdf.set_outline(simple_outline("Paragraph Chapter", 1));
    let tmp = TempDir::new("indent");
    let input = tmp.write("indent.pdf", &pdf.finish());
    let out = tmp.join("out");
    convert_ok(&lib, &input, &out, &[]);
    let md = read_markdown(&out, &input);
    assert!(
        md.contains("First paragraph begins at the margin and continues on a flush line."),
        "md={}",
        md
    );
    assert!(
        md.contains("Indented paragraph opens with an indent then returns to the margin and keeps going."),
        "md={}",
        md
    );
    assert!(md.contains("Another indented paragraph starts here and runs to its end."), "md={}", md);
    assert!(
        md.contains("A paragraph nearing the page bottom crosses the page boundary without a break. The continuation arrives on the next page."),
        "page-crossing paragraph was split or reordered:\n{}",
        md
    );
    validate_outputs(&out, &input, false);
}

#[test]
fn test_end_of_line_hyphenation_real_and_soft() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "The team felt self-");
        p.text(50.0, 118.0, 12.0, Font::Helvetica, "satisfied with the result.");
        p.text(50.0, 150.0, 12.0, Font::Helvetica, "An inter\u{00AD}");
        p.text(50.0, 168.0, 12.0, Font::Helvetica, "national effort followed.");
        p.text(50.0, 200.0, 12.0, Font::Helvetica, "People co\u{00AD}operate on the mid-line word.");
    });
    pdf.set_outline(simple_outline("Hyphen Chapter", 1));
    let tmp = TempDir::new("hyphen");
    let input = tmp.write("hyphen.pdf", &pdf.finish());
    let out = tmp.join("out");
    convert_ok(&lib, &input, &out, &[]);
    let md = read_markdown(&out, &input);
    assert!(md.contains("self-satisfied"), "real hyphen join wrong:\n{}", md);
    assert!(!md.contains("self- satisfied"), "stray space after hyphen:\n{}", md);
    assert!(md.contains("inter-national"), "soft hyphen line join wrong:\n{}", md);
    assert!(!md.contains("inter- national"), "stray space after soft hyphen:\n{}", md);
    assert!(md.contains("cooperate"), "mid-line soft hyphen should vanish:\n{}", md);
    assert!(!md.contains('\u{00AD}'), "soft hyphen leaked into output");
    let summary = validate_outputs(&out, &input, false);
    assert!(!summary.all_xhtml().contains('\u{00AD}'));
}

#[test]
fn test_ligatures_nbsp_and_non_latin_unicode() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(
            50.0,
            100.0,
            12.0,
            Font::Helvetica,
            "The \u{FB01}nal \u{FB02}ight o\u{FB00}ered a\u{FB03}x e\u{FB04}uent text.",
        );
        p.text(50.0, 125.0, 12.0, Font::Helvetica, "Words\u{00A0}joined\u{202F}by narrow NBSP.");
        p.text(50.0, 160.0, 12.0, Font::Helvetica, "Greek Καλημέρα and Cyrillic Привет survive.");
    });
    pdf.set_outline(simple_outline("Unicode Chapter", 1));
    let tmp = TempDir::new("unicode");
    let input = tmp.write("unicode.pdf", &pdf.finish());
    let out = tmp.join("out");
    convert_ok(&lib, &input, &out, &[]);
    let md = read_markdown(&out, &input);
    assert!(md.contains("The final flight offered affix effluent text."), "md={}", md);
    assert!(md.contains("Words joined by narrow NBSP."), "md={}", md);
    assert!(md.contains("Greek Καλημέρα and Cyrillic Привет survive."), "md={}", md);
    for bad in ['\u{FB00}', '\u{FB01}', '\u{FB02}', '\u{FB03}', '\u{FB04}', '\u{00A0}', '\u{202F}'] {
        assert!(!md.contains(bad), "un-normalized char {:?} leaked", bad);
    }
    let summary = validate_outputs(&out, &input, false);
    let all = summary.all_xhtml();
    assert!(all.contains("Καλημέρα") && all.contains("Привет"));
}

#[test]
fn test_curly_quotes_dashes_and_xml_escaping() {
    let lib = pdfium_or_skip!();
    let original = "She said “A & B < C > D” — it’s done…";
    let mut pdf = PdfBuilder::new();
    pdf.metadata("Tom & Jerry <Files>", "A. \"Quoted\" Writer");
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, original);
    });
    pdf.set_outline(simple_outline("Escaping Chapter", 1));
    let tmp = TempDir::new("escape");
    let input = tmp.write("escape.pdf", &pdf.finish());
    let out = tmp.join("out");
    convert_ok(&lib, &input, &out, &[]);
    let md = read_markdown(&out, &input);
    assert!(md.contains(original), "markdown should keep typography: {}", md);
    let summary = validate_outputs(&out, &input, false);
    let (_, xhtml) = summary.find_xhtml_containing("She said").expect("paragraph XHTML");
    assert!(xhtml.contains("&amp;"), "ampersand must be escaped in XHTML: {}", xhtml);
    assert!(xhtml.contains("&lt;") && xhtml.contains("&gt;"), "angle brackets not escaped");
    let doc = roxmltree::Document::parse_with_options(
        &xhtml,
        roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    )
    .unwrap();
    let p_text: String = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "p")
        .and_then(|n| n.text())
        .unwrap_or("")
        .to_string();
    assert_eq!(p_text, original, "round-tripped XHTML text changed");
    // Metadata with XML-special characters survives OPF escaping.
    assert!(summary.opf_xml.contains("Tom &amp; Jerry &lt;Files&gt;"));
    assert!(summary.opf_xml.contains("A. &quot;Quoted&quot; Writer"));
}

#[test]
fn test_two_column_reading_order_with_spanning_heading() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(
            45.0,
            70.0,
            20.0,
            Font::HelveticaBold,
            "A Wide Heading Spanning Across Both Text Columns",
        );
        for (i, line) in [
            "Left column first sentence here.",
            "Left column second sentence here.",
            "Left column third sentence here.",
        ]
        .iter()
        .enumerate()
        {
            p.text(50.0, 140.0 + i as f32 * 20.0, 12.0, Font::Helvetica, *line);
            p.text(
                320.0,
                140.0 + i as f32 * 20.0,
                12.0,
                Font::Helvetica,
                line.replace("Left", "Right"),
            );
        }
    });
    pdf.set_outline(simple_outline("Two Column Piece", 1));
    let tmp = TempDir::new("twocol");
    let input = tmp.write("twocol.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["tables"], 0, "columns must not be classified as a table");
    let md = read_markdown(&out, &input);
    let pos = |needle: &str| md.find(needle).unwrap_or_else(|| panic!("missing {:?} in\n{}", needle, md));
    let p_head = pos("A Wide Heading Spanning Across Both Text Columns");
    let p_l1 = pos("Left column first sentence here.");
    let p_l3 = pos("Left column third sentence here.");
    let p_r1 = pos("Right column first sentence here.");
    let p_r3 = pos("Right column third sentence here.");
    assert!(
        p_head < p_l1 && p_l1 < p_l3 && p_l3 < p_r1 && p_r1 < p_r3,
        "reading order wrong:\n{}",
        md
    );
    assert!(md.contains("Left column first sentence here. Left column second sentence here. Left column third sentence here."));
    assert!(md.contains("Right column first sentence here. Right column second sentence here. Right column third sentence here."));
    validate_outputs(&out, &input, false);
}

#[test]
fn test_three_column_reading_order_not_a_table() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(
            40.0,
            68.0,
            18.0,
            Font::HelveticaBold,
            "Three Column Layout With A Broad Heading Spanning Everything",
        );
        let cols = [(40.0, "Left", "alpha"), (235.0, "Middle", "beta"), (430.0, "Right", "gamma")];
        for (x, label, word) in cols {
            for (i, suffix) in ["opens.", "continues.", "closes."].iter().enumerate() {
                p.text(
                    x,
                    140.0 + i as f32 * 20.0,
                    12.0,
                    Font::Helvetica,
                    format!("{} column {} {}", label, word, suffix),
                );
            }
        }
    });
    pdf.set_outline(simple_outline("Three Column Piece", 1));
    let tmp = TempDir::new("threecol");
    let input = tmp.write("threecol.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["tables"], 0, "three columns of prose must not become a table");
    let md = read_markdown(&out, &input);
    let pos = |needle: &str| md.find(needle).unwrap_or_else(|| panic!("missing {:?} in\n{}", needle, md));
    let p_heading = pos("Three Column Layout");
    let l1 = pos("Left column alpha opens.");
    let l3 = pos("Left column alpha closes.");
    let m1 = pos("Middle column beta opens.");
    let m3 = pos("Middle column beta closes.");
    let r1 = pos("Right column gamma opens.");
    assert!(
        p_heading < l1 && l1 < l3 && l3 < m1 && m1 < m3 && m3 < r1,
        "three-column reading order wrong:\n{}",
        md
    );
    assert!(md.contains("Left column alpha opens. Left column alpha continues. Left column alpha closes."));
    assert!(md.contains("Middle column beta opens. Middle column beta continues. Middle column beta closes."));
    assert!(md.contains("Right column gamma opens. Right column gamma continues. Right column gamma closes."));
    validate_outputs(&out, &input, false);
}

#[test]
fn test_sidebar_text_box_preserved_in_reading_order() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "The main narrative starts on the left side");
        p.text(50.0, 118.0, 12.0, Font::Helvetica, "and flows down the main text column.");
        p.text(50.0, 136.0, 12.0, Font::Helvetica, "It should stay together as one paragraph.");
        p.text(400.0, 104.0, 10.0, Font::Helvetica, "Sidebar note:");
        p.text(400.0, 118.0, 10.0, Font::Helvetica, "historical context");
        p.text(400.0, 132.0, 10.0, Font::Helvetica, "for the reader.");
        p.stroke_rect(388.0, 88.0, 150.0, 56.0, 0.6, [0.4, 0.4, 0.4]);
    });
    pdf.set_outline(simple_outline("Sidebar Chapter", 1));
    let tmp = TempDir::new("sidebar");
    let input = tmp.write("sidebar.pdf", &pdf.finish());
    let out = tmp.join("out");
    convert_ok(&lib, &input, &out, &[]);
    let md = read_markdown(&out, &input);
    assert!(
        md.contains("The main narrative starts on the left side and flows down the main text column."),
        "body text disturbed by sidebar:\n{}",
        md
    );
    assert!(md.contains("Sidebar note:"), "sidebar text lost:\n{}", md);
    assert!(md.contains("historical context"), "sidebar text lost:\n{}", md);
    validate_outputs(&out, &input, false);
}

#[test]
fn test_running_headers_footers_and_page_numbers_removed() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    let body_lines = [
        "This is page one body text with enough words to establish the body size.",
        "This is page two body text with enough words to establish the body size.",
        "This is page three body text with enough words to establish the body size.",
    ];
    for (page_idx, body) in body_lines.iter().enumerate() {
        pdf.add_page(612.0, 792.0, |p| {
            p.text(50.0, 24.0, 8.0, Font::Helvetica, "THE RUNNING HEADER OF THE BOOK");
            p.text(280.0, 24.0, 8.0, Font::Helvetica, "Chapter Running Title");
            p.text(50.0, 760.0, 8.0, Font::Helvetica, "Repeated footer note");
            p.text(300.0, 776.0, 8.0, Font::Helvetica, format!("{}", page_idx + 1));
            p.text(50.0, 110.0, 12.0, Font::Helvetica, *body);
            if page_idx == 0 {
                p.text(50.0, 78.0, 12.0, Font::Helvetica, "Body near top margin remains.");
                p.text(50.0, 730.0, 12.0, Font::Helvetica, "Body near bottom margin remains.");
            }
        });
    }
    pdf.set_outline(simple_outline("Header Chapter", 1));
    let tmp = TempDir::new("headers");
    let input = tmp.write("headers.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["pages"], 3);
    let md = read_markdown(&out, &input);
    assert!(!md.contains("RUNNING HEADER"), "top running header leaked:\n{}", md);
    assert!(!md.contains("Chapter Running Title"), "top running chapter title leaked:\n{}", md);
    assert!(!md.contains("Repeated footer note"), "repeated footer leaked:\n{}", md);
    for l in md.lines() {
        let t = l.trim();
        assert!(t != "1" && t != "2" && t != "3", "page number leaked: {:?}", l);
    }
    assert!(md.contains("Body near top margin remains."), "body near top margin dropped");
    assert!(md.contains("Body near bottom margin remains."), "body near bottom margin dropped");
    for body in body_lines {
        assert!(md.contains(body), "page body missing: {}", body);
    }
    let summary = validate_outputs(&out, &input, false);
    let xhtml = summary.all_xhtml();
    assert!(!xhtml.contains("RUNNING HEADER"));
    assert!(!xhtml.contains("Repeated footer"));
}

#[test]
fn test_rotated_page_and_cropbox_keep_text() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page_with(
        support::pdf::PageOptions::new(612.0, 792.0).rotate(90),
        |p| {
            p.text(50.0, 120.0, 12.0, Font::Helvetica, "Rotated page keeps its text intact.");
            p.text(50.0, 140.0, 12.0, Font::Helvetica, "A second rotated line is present.");
        },
    );
    pdf.add_page_with(
        support::pdf::PageOptions::new(612.0, 792.0).crop_box([100.0, 100.0, 500.0, 700.0]),
        |p| {
            p.text(120.0, 200.0, 12.0, Font::Helvetica, "Crop box page keeps visible text.");
            p.text(120.0, 620.0, 12.0, Font::Helvetica, "Near the bottom of the crop window.");
        },
    );
    pdf.set_outline(simple_outline("Transform Chapter", 1));
    let tmp = TempDir::new("rotate");
    let input = tmp.write("rotate.pdf", &pdf.finish());
    let out = tmp.join("out");
    convert_ok(&lib, &input, &out, &[]);
    let md = read_markdown(&out, &input);
    assert!(md.contains("Rotated page keeps its text intact."), "rotated text lost:\n{}", md);
    assert!(md.contains("A second rotated line is present."), "rotated text lost:\n{}", md);
    assert!(md.contains("Crop box page keeps visible text."), "crop text lost:\n{}", md);
    assert!(md.contains("Near the bottom of the crop window."), "crop text lost:\n{}", md);
    validate_outputs(&out, &input, false);
}

#[test]
fn test_heading_detection_by_size_and_bold_inline() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 80.0, 20.0, Font::HelveticaBold, "Bold Big Heading");
        p.text(50.0, 120.0, 12.0, Font::Helvetica, "First body paragraph line begins normally.");
        p.text(50.0, 138.0, 12.0, Font::Helvetica, "Its second line also sits at the margin.");
        p.text(190.0, 184.0, 18.0, Font::Times, "Centered Large Section");
        p.text(50.0, 224.0, 12.0, Font::Helvetica, "After the section heading body text resumes.");
        p.runs(
            50.0,
            260.0,
            12.0,
            &[
                (Font::Helvetica, "This has "),
                (Font::HelveticaBold, "bold words"),
                (Font::Helvetica, " inside a normal paragraph."),
            ],
        );
    });
    pdf.set_outline(simple_outline("Heading Chapter", 1));
    let tmp = TempDir::new("headings");
    let input = tmp.write("headings.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    let md = read_markdown(&out, &input);
    assert!(md.contains("### Bold Big Heading"), "bold heading not detected:\n{}", md);
    assert!(md.contains("### Centered Large Section"), "large centered heading not detected:\n{}", md);
    assert!(
        md.contains("This has **bold words** inside a normal paragraph."),
        "inline bold misclassified as heading:\n{}",
        md
    );
    assert!(!md.contains("### This has"), "inline bold line became a heading");
    assert_eq!(report["headings"], 3, "section title + two detected headings: {}", report);
    let summary = validate_outputs(&out, &input, false);
    let all = summary.all_xhtml();
    assert!(all.contains("<h3>Bold Big Heading</h3>"));
    assert!(all.contains("<strong>bold words</strong>"));
}

#[test]
fn test_drop_caps_plain_and_quoted_merge_without_space() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 104.0, 12.0, Font::Helvetica, "A normal opening paragraph at the margin");
        p.text(50.0, 122.0, 12.0, Font::Helvetica, "establishes the body font size clearly.");
        p.text(50.0, 204.0, 36.0, Font::HelveticaBold, "I");
        p.text(78.0, 184.0, 12.0, Font::Helvetica, "n the beginning the story opened quietly");
        p.text(78.0, 204.0, 12.0, Font::Helvetica, "and continued with steady resolve.");
        p.text(50.0, 300.0, 36.0, Font::HelveticaBold, "\"W");
        p.text(92.0, 280.0, 12.0, Font::Helvetica, "hen the door opened everything changed");
        p.text(92.0, 300.0, 12.0, Font::Helvetica, "for everyone in the room.");
    });
    pdf.set_outline(simple_outline("Drop Cap Chapter", 1));
    let tmp = TempDir::new("dropcap");
    let input = tmp.write("dropcap.pdf", &pdf.finish());
    let out = tmp.join("out");
    convert_ok(&lib, &input, &out, &[]);
    let md = read_markdown(&out, &input);
    assert!(
        md.contains("In the beginning the story opened quietly and continued with steady resolve."),
        "plain drop cap did not merge:\n{}",
        md
    );
    assert!(
        md.contains("\"When the door opened everything changed for everyone in the room."),
        "quoted drop cap did not merge:\n{}",
        md
    );
    assert!(!md.contains("\nI\n"), "standalone drop cap leaked");
    assert!(!md.contains("\"W\n"), "standalone quoted drop cap leaked");
    validate_outputs(&out, &input, false);
}

#[test]
fn test_epigraph_blockquote_with_poetry_lines_and_attribution() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(72.0, 90.0, 10.0, Font::Helvetica, "A quiet verse begins the chapter here");
        p.text(72.0, 106.0, 10.0, Font::Helvetica, "and a second line of poetry follows");
        p.text(72.0, 122.0, 10.0, Font::Helvetica, "with a third line closing the stanza.");
        p.text(120.0, 142.0, 10.0, Font::Helvetica, "—Sage of the Hills");
        p.text(50.0, 220.0, 12.0, Font::Helvetica, "Body text follows the epigraph block normally and keeps going for a while.");
        p.text(50.0, 238.0, 12.0, Font::Helvetica, "The main prose continues in full size with plenty of ordinary words here.");
        p.text(50.0, 256.0, 12.0, Font::Helvetica, "Several more words establish that body text is definitely the dominant size.");
    });
    pdf.set_outline(simple_outline("Epigraph Chapter", 1));
    let tmp = TempDir::new("epigraph");
    let input = tmp.write("epigraph.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["blockquotes"], 1);
    let md = read_markdown(&out, &input);
    for line in [
        "> A quiet verse begins the chapter here",
        "> and a second line of poetry follows",
        "> with a third line closing the stanza.",
        "> —Sage of the Hills",
    ] {
        assert!(md.contains(line), "missing blockquote line {:?}:\n{}", line, md);
    }
    assert!(!md.contains("> Body text follows"), "body text pulled into epigraph");
    let summary = validate_outputs(&out, &input, false);
    let all = summary.all_xhtml();
    assert!(all.contains("<blockquote>"));
    assert!(all.matches("<br/>").count() >= 3, "poetry line breaks missing: {}", all);
}

#[test]
fn test_scene_break_variants() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        let mut y = 100.0;
        let add_para = |p: &mut support::pdf::PageWriter, text: &str, y: &mut f32| {
            p.text(50.0, *y, 12.0, Font::Helvetica, text);
            *y += 18.0;
        };
        add_para(p, "The first scene ends with a simple sentence.", &mut y);
        p.text(270.0, y + 14.0, 12.0, Font::Helvetica, "* * *");
        y += 50.0;
        add_para(p, "The second scene starts after a spaced star break.", &mut y);
        p.text(270.0, y + 14.0, 12.0, Font::Helvetica, "***");
        y += 50.0;
        add_para(p, "The third scene follows a compact star break.", &mut y);
        p.text(270.0, y + 14.0, 12.0, Font::Helvetica, "· · ·");
        y += 50.0;
        add_para(p, "The fourth scene follows a dot break harmlessly.", &mut y);
    });
    pdf.set_outline(simple_outline("Scene Chapter", 1));
    let tmp = TempDir::new("scene");
    let input = tmp.write("scene.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["scene_breaks"], 3, "report={}", report);
    let md = read_markdown(&out, &input);
    assert_eq!(md.matches("* * *").count(), 3, "md={}", md);
    for text in [
        "The first scene ends with a simple sentence.",
        "The second scene starts after a spaced star break.",
        "The third scene follows a compact star break.",
        "The fourth scene follows a dot break harmlessly.",
    ] {
        assert!(md.contains(text), "missing paragraph {}: {}", text, md);
    }
    assert!(!md.contains("· · ·"), "dot scene break should be normalized");
    validate_outputs(&out, &input, false);
}

#[test]
fn test_bullet_numbered_and_nested_lists() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 90.0, 12.0, Font::Helvetica, "Introductory paragraph before the lists.");
        p.text(72.0, 130.0, 12.0, Font::Helvetica, "- Outer bullet one");
        p.text(72.0, 148.0, 12.0, Font::Helvetica, "- Outer bullet two");
        p.text(92.0, 166.0, 12.0, Font::Helvetica, "- Inner bullet alpha");
        p.text(92.0, 184.0, 12.0, Font::Helvetica, "- Inner bullet beta");
        p.text(72.0, 202.0, 12.0, Font::Helvetica, "- Outer bullet three");
        p.text(72.0, 240.0, 12.0, Font::Helvetica, "1. First numbered step");
        p.text(72.0, 258.0, 12.0, Font::Helvetica, "2. Second numbered step");
        p.text(50.0, 300.0, 12.0, Font::Helvetica, "Closing paragraph after the lists.");
    });
    pdf.set_outline(simple_outline("List Chapter", 1));
    let tmp = TempDir::new("lists");
    let input = tmp.write("lists.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["lists"], 3, "outer + inner + ordered lists: {}", report);
    let md = read_markdown(&out, &input);
    assert!(md.contains("- Outer bullet one"), "md={}", md);
    assert!(md.contains("- Outer bullet two"), "md={}", md);
    assert!(md.contains("  - Inner bullet alpha"), "nested Markdown list indent missing:\n{}", md);
    assert!(md.contains("  - Inner bullet beta"), "nested Markdown list indent missing:\n{}", md);
    assert!(md.contains("- Outer bullet three"), "md={}", md);
    assert!(md.contains("1. First numbered step"), "md={}", md);
    assert!(md.contains("2. Second numbered step"), "md={}", md);
    let summary = validate_outputs(&out, &input, false);
    let all = summary.all_xhtml();
    assert!(
        all.contains("<ul><li>Outer bullet one</li><li>Outer bullet two<ul><li>Inner bullet alpha</li><li>Inner bullet beta</li></ul></li><li>Outer bullet three</li></ul>"),
        "nested list XHTML wrong:\n{}",
        all
    );
    assert!(all.contains("<ol><li>First numbered step</li><li>Second numbered step</li></ol>"));
}

#[test]
fn test_monospace_code_lines_stay_separate() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 90.0, 12.0, Font::Helvetica, "The listing below should stay line by line.");
        p.text(72.0, 140.0, 10.0, Font::Courier, "let value = 42;");
        p.text(72.0, 154.0, 10.0, Font::Courier, "let doubled = value * 2;");
        p.text(72.0, 168.0, 10.0, Font::Courier, "return doubled;");
        p.text(50.0, 210.0, 12.0, Font::Helvetica, "The paragraph after the code returns to serif.");
    });
    pdf.set_outline(simple_outline("Code Chapter", 1));
    let tmp = TempDir::new("code");
    let input = tmp.write("code.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["code_blocks"], 1, "report={}", report);
    let md = read_markdown(&out, &input);
    assert!(
        md.contains("```\nlet value = 42;\nlet doubled = value * 2;\nreturn doubled;\n```"),
        "code block lines were not kept separate:\n{}",
        md
    );
    let summary = validate_outputs(&out, &input, false);
    assert!(summary
        .all_xhtml()
        .contains("<pre><code>let value = 42;\nlet doubled = value * 2;\nreturn doubled;</code></pre>"));
}

#[test]
fn test_rtl_scripts_preserve_unicode_text_without_reordering() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "Arabic مرحبا بالعالم and Hebrew שלום עולם stay intact.");
        p.text(50.0, 120.0, 12.0, Font::Helvetica, "A second ordinary line establishes the paragraph body.");
    });
    pdf.set_outline(simple_outline("RTL Caveat Chapter", 1));
    let tmp = TempDir::new("rtl");
    let input = tmp.write("rtl.pdf", &pdf.finish());
    let out = tmp.join("out");
    convert_ok(&lib, &input, &out, &[]);
    let md = read_markdown(&out, &input);
    assert!(md.contains("مرحبا بالعالم"), "Arabic text lost or reordered:\n{}", md);
    assert!(md.contains("שלום עולם"), "Hebrew text lost or reordered:\n{}", md);
    let summary = validate_outputs(&out, &input, false);
    let all = summary.all_xhtml();
    assert!(all.contains("مرحبا بالعالم") && all.contains("שלום עולם"));
}
