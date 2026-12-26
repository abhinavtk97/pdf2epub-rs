mod support;

use support::harness::{convert_ok, read_markdown, TempDir};
use support::pdf::{Font, OutlineEntry, PdfBuilder};
use support::validate::validate_outputs;

fn one_chapter(title: &str) -> Vec<OutlineEntry> {
    vec![OutlineEntry::new(1, title, 1)]
}

#[test]
fn test_paragraph_style_numbered_list_groups_wrapped_items_and_stops_cleanly() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        // Body margin is 77 with first-line paragraphs indented to 102, like
        // typical reflowed book PDFs.  List markers share the paragraph indent
        // and wrapped list lines return to the margin.
        p.text(102.0, 100.0, 12.0, Font::Helvetica, "The harbor report lists three groups that");
        p.text(77.0, 118.0, 12.0, Font::Helvetica, "keep the coast safe through every season:");
        p.text(102.0, 136.0, 12.0, Font::Helvetica, "1. The first group tends the harbor lights and");
        p.text(77.0, 154.0, 12.0, Font::Helvetica, "records every vessel entering the bay;");
        p.text(102.0, 172.0, 12.0, Font::Helvetica, "2. The second group repairs the stone seawall and");
        p.text(77.0, 190.0, 12.0, Font::Helvetica, "keeps the tide tables accurate;");
        p.text(102.0, 208.0, 12.0, Font::Helvetica, "3. The third group manages the museum archive.");
        p.text(77.0, 226.0, 12.0, Font::Helvetica, "It also answers visitor questions.");
        // Adjacent new paragraph at the same first-line indent as the markers.
        p.text(102.0, 244.0, 12.0, Font::Helvetica, "A closing paragraph begins after the list ends");
        p.text(77.0, 262.0, 12.0, Font::Helvetica, "and wraps onto a second line outside the list.");
    });
    pdf.set_outline(one_chapter("Harbor Notes"));
    let tmp = TempDir::new("para_list");
    let input = tmp.write("para_list.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["lists"], 1, "report.lists should count list elements, not items: {}", report);
    assert_eq!(report["paragraphs"], 2, "only intro and closing paragraphs outside the list: {}", report);
    let md = read_markdown(&out, &input);
    assert!(
        md.contains("1. The first group tends the harbor lights and records every vessel entering the bay;"),
        "list item 1 wrap not grouped:\n{}",
        md
    );
    assert!(
        md.contains("2. The second group repairs the stone seawall and keeps the tide tables accurate;"),
        "list item 2 wrap not grouped:\n{}",
        md
    );
    assert!(
        md.contains("3. The third group manages the museum archive. It also answers visitor questions."),
        "list item 3 wrap not grouped:\n{}",
        md
    );
    assert!(
        md.contains("A closing paragraph begins after the list ends and wraps onto a second line outside the list."),
        "closing paragraph missing:\n{}",
        md
    );
    let summary = validate_outputs(&out, &input, false);
    let all = summary.all_xhtml();
    assert_eq!(all.matches("<ol>").count(), 1, "one ordered list element:\n{}", all);
    assert_eq!(all.matches("<li>").count(), 3, "three list items:\n{}", all);
    assert!(all.contains("<li>The first group tends the harbor lights and records every vessel entering the bay;</li>"));
    assert!(all.contains("<li>The third group manages the museum archive. It also answers visitor questions.</li>"));
    assert!(all.contains("<p>A closing paragraph begins after the list ends and wraps onto a second line outside the list.</p>"));
    let close_pos = all.find("</ol>").unwrap();
    let closing_pos = all.find("A closing paragraph begins").unwrap();
    assert!(closing_pos > close_pos, "closing paragraph was swallowed by the list:\n{}", all);
}

#[test]
fn test_margin_anchored_numbered_list_groups_hanging_continuations() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "Two steps keep the lantern room tidy:");
        p.text(50.0, 130.0, 12.0, Font::Helvetica, "1. Trim the wick and polish the glass lens");
        p.text(68.0, 148.0, 12.0, Font::Helvetica, "before the evening watch begins.");
        p.text(50.0, 166.0, 12.0, Font::Helvetica, "2. Record the oil level and note any");
        p.text(68.0, 184.0, 12.0, Font::Helvetica, "small repairs needed for tomorrow.");
        p.text(68.0, 214.0, 12.0, Font::Helvetica, "A second paragraph inside the same item notes");
        p.text(68.0, 232.0, 12.0, Font::Helvetica, "the brass fittings.");
        p.text(60.0, 270.0, 12.0, Font::Helvetica, "A separate paragraph follows after the list with");
        p.text(50.0, 288.0, 12.0, Font::Helvetica, "one more line at the usual margin.");
    });
    pdf.set_outline(one_chapter("Lantern Notes"));
    let tmp = TempDir::new("hanging_list");
    let input = tmp.write("hanging_list.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["lists"], 1, "two items must still be one list element: {}", report);
    let md = read_markdown(&out, &input);
    assert!(
        md.contains("1. Trim the wick and polish the glass lens before the evening watch begins."),
        "hanging continuation missing:\n{}",
        md
    );
    assert!(
        md.contains("2. Record the oil level and note any small repairs needed for tomorrow. A second paragraph inside the same item notes the brass fittings."),
        "hanging continuation/continuation paragraph missing:\n{}",
        md
    );
    let summary = validate_outputs(&out, &input, false);
    let all = summary.all_xhtml();
    assert_eq!(all.matches("<ol>").count(), 1, "xhtml:\n{}", all);
    assert_eq!(all.matches("<li>").count(), 2, "xhtml:\n{}", all);
    assert!(all.contains("<li>Trim the wick and polish the glass lens before the evening watch begins.</li>"));
    assert!(all.contains("<li>Record the oil level and note any small repairs needed for tomorrow. A second paragraph inside the same item notes the brass fittings.</li>"));
    assert!(all.contains("<p>A separate paragraph follows after the list with one more line at the usual margin.</p>"));
}

#[test]
fn test_list_like_prose_initials_editions_and_asterisks_are_not_lists() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "The elder architect reminded everyone that");
        p.text(50.0, 118.0, 12.0, Font::Helvetica, "I. Tern's bridge designs won several awards.");
        p.text(150.0, 160.0, 12.0, Font::Helvetica, "P. Harbor Press edition / May 2001");
        p.text(120.0, 178.0, 12.0, Font::Helvetica, "G. Seawall Books edition / June 2003");
        p.text(50.0, 220.0, 12.0, Font::Helvetica, "* This asterisk note explains a small detail and wraps");
        p.text(50.0, 238.0, 12.0, Font::Helvetica, "onto another line as ordinary prose.");
    });
    pdf.set_outline(one_chapter("Front Matter Notes"));
    let tmp = TempDir::new("list_false");
    let input = tmp.write("list_false.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["lists"], 0, "prose tokens and an asterisk footnote are not lists: {}", report);
    let md = read_markdown(&out, &input);
    assert!(
        md.contains("The elder architect reminded everyone that I. Tern's bridge designs won several awards."),
        "list heuristic consumed the prose token I.:\n{}",
        md
    );
    assert!(md.contains("P. Harbor Press edition / May 2001"), "P. initial lost:\n{}", md);
    assert!(md.contains("G. Seawall Books edition / June 2003"), "G. initial lost:\n{}", md);
    assert!(
        md.contains("* This asterisk note explains a small detail and wraps onto another line as ordinary prose."),
        "asterisk footnote altered or split:\n{}",
        md
    );
    let summary = validate_outputs(&out, &input, false);
    let all = summary.all_xhtml();
    assert!(!all.contains("<ol>") && !all.contains("<ul>") && !all.contains("<li>"), "unexpected list:\n{}", all);
}

#[test]
fn test_centered_copyright_block_merges_wrapped_lines_into_two_paragraphs() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(170.0, 100.0, 12.0, Font::Helvetica, "This edition is published by Harbor House Press and");
        p.text(150.0, 118.0, 12.0, Font::Helvetica, "distributed by Seawall Book Company for readers");
        p.text(180.0, 136.0, 12.0, Font::Helvetica, "everywhere; all rights are reserved by the publisher");
        p.text(140.0, 154.0, 12.0, Font::Helvetica, "including the right to reproduce this volume.");
        p.text(160.0, 192.0, 12.0, Font::Helvetica, "Cataloging data is recorded by the national library");
        p.text(130.0, 210.0, 12.0, Font::Helvetica, "association for reference and research use.");
    });
    pdf.set_outline(one_chapter("Copyright Notice"));
    let tmp = TempDir::new("copyright_wrap");
    let input = tmp.write("copyright_wrap.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["paragraphs"], 2, "wrapped centered lines should form two paragraphs: {}", report);
    let md = read_markdown(&out, &input);
    let first = "This edition is published by Harbor House Press and distributed by Seawall Book Company for readers everywhere; all rights are reserved by the publisher including the right to reproduce this volume.";
    let second = "Cataloging data is recorded by the national library association for reference and research use.";
    assert!(md.contains(first), "centered wrapped block split:\n{}", md);
    assert!(md.contains(second), "second centered wrapped block split:\n{}", md);
    let summary = validate_outputs(&out, &input, false);
    assert_eq!(summary.all_xhtml().matches("<p>").count(), 2, "xhtml:\n{}", summary.all_xhtml());
}

#[test]
fn test_transcript_uppercase_speaker_labels_group_per_turn() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(77.0, 100.0, 12.0, Font::Helvetica, "HARBORMASTER: When did the signal lantern go dark");
        p.text(95.0, 118.0, 12.0, Font::Helvetica, "during the storm?");
        p.text(77.0, 136.0, 12.0, Font::Helvetica, "KEEPER: It failed shortly after midnight, and we");
        p.text(95.0, 154.0, 12.0, Font::Helvetica, "relit it before the morning ferry arrived.");
        p.text(77.0, 172.0, 12.0, Font::Helvetica, "HARBORMASTER: Did the tide ledger record the delay?");
        p.text(77.0, 190.0, 12.0, Font::Helvetica, "KEEPER: Yes, the entry notes both the failure and");
        p.text(95.0, 208.0, 12.0, Font::Helvetica, "the quick repair.");
    });
    pdf.set_outline(vec![OutlineEntry::new(1, "Harbor Transcript", 1)]);
    let tmp = TempDir::new("speaker_transcript");
    let input = tmp.write("speaker_transcript.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["paragraphs"], 4, "each speaker turn should be one paragraph: {}", report);
    let md = read_markdown(&out, &input);
    assert!(md.contains("HARBORMASTER: When did the signal lantern go dark during the storm?"), "md={}", md);
    assert!(
        md.contains("KEEPER: It failed shortly after midnight, and we relit it before the morning ferry arrived."),
        "md={}",
        md
    );
    assert!(md.contains("HARBORMASTER: Did the tide ledger record the delay?"), "md={}", md);
    assert!(md.contains("KEEPER: Yes, the entry notes both the failure and the quick repair."), "md={}", md);
    assert!(!md.contains("\n\nduring the storm?"), "continuation line split from speaker:\n{}", md);
    let summary = validate_outputs(&out, &input, false);
    assert_eq!(summary.all_xhtml().matches("<p>").count(), 4, "xhtml:\n{}", summary.all_xhtml());
}

#[test]
fn test_qa_label_transcript_merges_wrapped_answers() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(77.0, 100.0, 12.0, Font::Helvetica, "Q: How does the lighthouse keeper record the tide?");
        p.text(77.0, 118.0, 12.0, Font::Helvetica, "A: The keeper writes each reading in a bound ledger and");
        p.text(95.0, 136.0, 12.0, Font::Helvetica, "checks the entries against the harbor clock.");
        p.text(77.0, 154.0, 12.0, Font::Helvetica, "Q: What happens when the lantern fails at night?");
        p.text(77.0, 172.0, 12.0, Font::Helvetica, "A: The keeper rings the bell and notes the time of the");
        p.text(95.0, 190.0, 12.0, Font::Helvetica, "failure before repairing the lamp.");
    });
    pdf.set_outline(one_chapter("Keeper Interview"));
    let tmp = TempDir::new("qa_transcript");
    let input = tmp.write("qa_transcript.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["paragraphs"], 4, "Q and A turns should each stay one paragraph: {}", report);
    let md = read_markdown(&out, &input);
    assert!(
        md.contains("A: The keeper writes each reading in a bound ledger and checks the entries against the harbor clock."),
        "md={}",
        md
    );
    assert!(
        md.contains("A: The keeper rings the bell and notes the time of the failure before repairing the lamp."),
        "md={}",
        md
    );
    assert!(!md.contains("\n\nchecks the entries"), "answer wrap split:\n{}", md);
    let summary = validate_outputs(&out, &input, false);
    assert_eq!(summary.all_xhtml().matches("<p>").count(), 4, "xhtml:\n{}", summary.all_xhtml());
}

#[test]
fn test_hyphen_space_joins_in_paragraphs_and_lists_without_touching_spaced_dashes() {
    let lib = pdfium_or_skip!();
    let mut pdf = PdfBuilder::new();
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "The keeper described a long- awaited arrival at the");
        p.text(50.0, 118.0, 12.0, Font::Helvetica, "mid- afternoon hour, beneath a snow- covered roof and");
        p.text(50.0, 136.0, 12.0, Font::Helvetica, "sun- powered lamps near the well- kept pier.");
        p.text(50.0, 172.0, 12.0, Font::Helvetica, "A copper- colored bell hung above the old watch-");
        p.text(50.0, 190.0, 12.0, Font::Helvetica, "tower door.");
        p.text(50.0, 226.0, 12.0, Font::Helvetica, "The bell rang - twice - before anyone answered.");
        p.text(72.0, 270.0, 12.0, Font::Helvetica, "1. A long- awaited repair followed the shore path.");
        p.text(72.0, 288.0, 12.0, Font::Helvetica, "2. The keeper marked the snow- covered steps.");
    });
    pdf.set_outline(one_chapter("Bell Notes"));
    let tmp = TempDir::new("hyphen_space");
    let input = tmp.write("hyphen_space.pdf", &pdf.finish());
    let out = tmp.join("out");
    let report = convert_ok(&lib, &input, &out, &[]);
    assert_eq!(report["lists"], 1, "report={}", report);
    let md = read_markdown(&out, &input);
    assert!(
        md.contains("The keeper described a long-awaited arrival at the mid-afternoon hour, beneath a snow-covered roof and sun-powered lamps near the well-kept pier."),
        "inline hyphen-space joins failed:\n{}",
        md
    );
    assert!(md.contains("A copper-colored bell hung above the old watch-tower door."), "md={}", md);
    assert!(md.contains("The bell rang - twice - before anyone answered."), "spaced dashes must stay spaced:\n{}", md);
    assert!(md.contains("1. A long-awaited repair followed the shore path."), "list hyphen join failed:\n{}", md);
    assert!(md.contains("2. The keeper marked the snow-covered steps."), "list hyphen join failed:\n{}", md);
    for bad in [
        "long- awaited",
        "mid- afternoon",
        "snow- covered",
        "sun- powered",
        "well- kept",
        "copper- colored",
        "watch- tower",
    ] {
        assert!(!md.contains(bad), "residual hyphen-space {:?} leaked:\n{}", bad, md);
    }
    validate_outputs(&out, &input, false);
}
