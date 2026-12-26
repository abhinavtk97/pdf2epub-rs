// XHTML, Markdown, EPUB 3, navigation and NCX rendering.

use crate::model::*;
use crate::text::{attr_escape, runs_text, slugify, xml_escape};
use std::fs::File;
use std::io::{Cursor, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

fn runs_to_html(runs: &[(String, bool)]) -> String {
    let mut out = String::new();
    for (text, bold) in runs {
        let esc = xml_escape(text);
        if *bold && !text.trim().is_empty() {
            out.push_str("<strong>");
            out.push_str(&esc);
            out.push_str("</strong>");
        } else {
            out.push_str(&esc);
        }
    }
    out
}

fn runs_to_md(runs: &[(String, bool)]) -> String {
    let mut out = String::new();
    for (text, bold) in runs {
        if *bold && !text.trim().is_empty() {
            out.push_str("**");
            out.push_str(text);
            out.push_str("**");
        } else {
            out.push_str(text);
        }
    }
    out
}

fn md_table_escape(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

fn list_to_xhtml(block: &ListBlock) -> String {
    let tag = if block.ordered { "ol" } else { "ul" };
    let mut out = format!("<{}>", tag);
    for item in &block.items {
        out.push_str("<li>");
        out.push_str(&runs_to_html(&item.runs));
        for child in &item.children {
            out.push_str(&list_to_xhtml(child));
        }
        out.push_str("</li>");
    }
    out.push_str(&format!("</{}>", tag));
    out
}

fn list_to_markdown(block: &ListBlock, depth: usize, lines: &mut Vec<String>) {
    let indent = "  ".repeat(depth);
    for (i, item) in block.items.iter().enumerate() {
        let marker = if block.ordered { format!("{}.", i + 1) } else { "-".to_string() };
        lines.push(format!("{}{} {}", indent, marker, runs_to_md(&item.runs)));
        for child in &item.children {
            list_to_markdown(child, depth + 1, lines);
        }
    }
}

pub fn section_heading_level(depth: usize) -> u8 {
    (depth + 1).min(6) as u8
}

pub fn section_to_xhtml(section: &Section, language: &str) -> String {
    let level = section_heading_level(section.depth);
    let mut body: Vec<String> = Vec::new();
    body.push(format!("<h{}>{}</h{}>", level, xml_escape(&section.title), level));
    for item in &section.items {
        match item {
            Item::Heading { level, text } => {
                let l = (*level).clamp(1, 6);
                body.push(format!("<h{}>{}</h{}>", l, xml_escape(text), l));
            }
            Item::Paragraph { runs } => {
                body.push(format!("<p>{}</p>", runs_to_html(runs)));
            }
            Item::Blockquote { lines } => {
                let inner = lines.iter().map(|r| runs_to_html(r)).collect::<Vec<_>>().join("<br/>\n");
                body.push(format!("<blockquote><p>{}</p></blockquote>", inner));
            }
            Item::SceneBreak => {
                body.push("<p class=\"scene\">* * *</p>".to_string());
            }
            Item::Image { filename, caption, alt } => {
                let alt_text = if !alt.is_empty() { alt.clone() } else { caption.clone() };
                let src = attr_escape(&format!("images/{}", filename));
                if caption.is_empty() {
                    body.push(format!("<figure><img src=\"{}\" alt=\"{}\"/></figure>", src, attr_escape(&alt_text)));
                } else {
                    body.push(format!(
                        "<figure><img src=\"{}\" alt=\"{}\"/><figcaption>{}</figcaption></figure>",
                        src, attr_escape(&alt_text), xml_escape(caption)
                    ));
                }
            }
            Item::Table { rows, has_header, caption } => {
                let mut t = String::from("<table>");
                if !caption.is_empty() {
                    t.push_str(&format!("<caption>{}</caption>", xml_escape(caption)));
                }
                let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
                let mut start_row = 0usize;
                if *has_header && !rows.is_empty() {
                    t.push_str("<thead><tr>");
                    for ci in 0..ncols {
                        let cell = rows[0].get(ci).map(|s| s.as_str()).unwrap_or("");
                        t.push_str(&format!("<th>{}</th>", xml_escape(cell)));
                    }
                    t.push_str("</tr></thead>");
                    start_row = 1;
                }
                t.push_str("<tbody>");
                for row in rows.iter().skip(start_row) {
                    t.push_str("<tr>");
                    for ci in 0..ncols {
                        let cell = row.get(ci).map(|s| s.as_str()).unwrap_or("");
                        t.push_str(&format!("<td>{}</td>", xml_escape(cell)));
                    }
                    t.push_str("</tr>");
                }
                t.push_str("</tbody></table>");
                body.push(t);
            }
            Item::List(block) => {
                body.push(list_to_xhtml(block));
            }
            Item::Code { text } => {
                body.push(format!("<pre><code>{}</code></pre>", xml_escape(text)));
            }
            Item::Formula { filename, text } => {
                let src = attr_escape(&format!("images/{}", filename));
                let cap = if text.is_empty() { String::new() } else { format!("<figcaption>{}</figcaption>", xml_escape(text)) };
                body.push(format!(
                    "<figure class=\"formula\"><img src=\"{}\" alt=\"{}\"/>{}</figure>",
                    src, attr_escape(text), cap
                ));
            }
            Item::Footnote { lines } => {
                let inner = lines.iter().map(|r| runs_to_html(r)).collect::<Vec<_>>().join("<br/>\n");
                body.push(format!("<aside class=\"footnote\"><p>{}</p></aside>", inner));
            }
        }
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"{lang}\" lang=\"{lang}\">\n\
<head>\n  <meta charset=\"utf-8\"/>\n  <title>{title}</title>\n  <link rel=\"stylesheet\" type=\"text/css\" href=\"styles.css\"/>\n</head>\n\
<body>\n{body}\n</body>\n</html>\n",
        lang = attr_escape(language),
        title = xml_escape(&section.title),
        body = body.join("\n"),
    )
}

pub fn section_to_markdown(section: &Section) -> String {
    let level = section_heading_level(section.depth);
    let mut parts: Vec<String> = vec![format!("{} {}", "#".repeat(level as usize), section.title)];
    for item in &section.items {
        match item {
            Item::Heading { level, text } => {
                parts.push(format!("{} {}", "#".repeat((*level).clamp(1, 6) as usize), text));
            }
            Item::Paragraph { runs } => {
                parts.push(runs_to_md(runs));
            }
            Item::Blockquote { lines } => {
                let bq = lines.iter().map(|r| format!("> {}", runs_to_md(r))).collect::<Vec<_>>().join("\n");
                parts.push(bq);
            }
            Item::SceneBreak => parts.push("* * *".to_string()),
            Item::Image { filename, caption, alt } => {
                let a = if !alt.is_empty() { alt } else { caption };
                parts.push(format!("![{}](images/{})", a, filename));
            }
            Item::Table { rows, has_header, caption } => {
                let mut md = String::new();
                if !caption.is_empty() {
                    md.push_str(caption);
                    md.push_str("\n\n");
                }
                let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
                if *has_header && !rows.is_empty() {
                    md.push_str(&format!(
                        "| {} |\n",
                        (0..ncols).map(|ci| md_table_escape(rows[0].get(ci).map(|s| s.as_str()).unwrap_or(""))).collect::<Vec<_>>().join(" | ")
                    ));
                    md.push_str(&format!("| {} |\n", vec!["---"; ncols].join(" | ")));
                    for row in rows.iter().skip(1) {
                        md.push_str(&format!(
                            "| {} |\n",
                            (0..ncols).map(|ci| md_table_escape(row.get(ci).map(|s| s.as_str()).unwrap_or(""))).collect::<Vec<_>>().join(" | ")
                        ));
                    }
                } else {
                    md.push_str(&format!("| {} |\n", vec![""; ncols].join(" | ")));
                    md.push_str(&format!("| {} |\n", vec!["---"; ncols].join(" | ")));
                    for row in rows.iter() {
                        md.push_str(&format!(
                            "| {} |\n",
                            (0..ncols).map(|ci| md_table_escape(row.get(ci).map(|s| s.as_str()).unwrap_or(""))).collect::<Vec<_>>().join(" | ")
                        ));
                    }
                }
                parts.push(md.trim_end().to_string());
            }
            Item::List(block) => {
                let mut lines = Vec::new();
                list_to_markdown(block, 0, &mut lines);
                parts.push(lines.join("\n"));
            }
            Item::Code { text } => {
                parts.push(format!("```\n{}\n```", text));
            }
            Item::Formula { filename, text } => {
                parts.push(format!("![{}](images/{})", text, filename));
            }
            Item::Footnote { lines } => {
                let joined = lines.iter().map(|r| runs_text(r)).collect::<Vec<_>>().join(" ");
                parts.push(format!("[^note]: {}", joined));
            }
        }
    }
    parts.join("\n\n")
}

pub fn build_markdown(sections: &[Section]) -> String {
    let mut chunks: Vec<String> = Vec::new();
    for sec in sections {
        if !sec.filename.is_empty() {
            chunks.push(section_to_markdown(sec));
        }
    }
    format!("{}\n", chunks.join("\n\n").trim_end())
}

pub const CSS: &str = r#"@charset "UTF-8";
html, body { margin: 0; padding: 0; }
body {
  font-family: Georgia, "Times New Roman", serif;
  line-height: 1.45;
  margin: 0 5%;
  text-align: left;
}
h1, h2, h3, h4, h5, h6 {
  text-align: center;
  line-height: 1.2;
  margin: 1.4em 0 0.8em;
  font-weight: bold;
}
p { margin: 0; text-indent: 1.5em; }
p.scene { text-align: center; text-indent: 0; margin: 1.2em 0; letter-spacing: 0.2em; }
blockquote { margin: 1.2em 2em; font-style: italic; }
aside.footnote { font-size: 0.85em; margin: 0.8em 1.5em; }
blockquote p { text-indent: 0; }
figure { margin: 1em auto; text-align: center; text-indent: 0; }
figure img { max-width: 100%; height: auto; }
figcaption { font-size: 0.9em; font-style: italic; margin-top: 0.4em; }
table { border-collapse: collapse; margin: 1em auto; }
th, td { border: 1px solid #888; padding: 0.25em 0.5em; vertical-align: top; }
caption { font-weight: bold; margin-bottom: 0.4em; }
pre { white-space: pre-wrap; font-family: monospace; }
ul, ol { margin: 0.8em 0 0.8em 1.5em; }
li { margin: 0.2em 0; }
"#;

fn render_nav_nodes(nodes: &[Section]) -> String {
    let mut lines: Vec<String> = vec!["<ol>".to_string()];
    for node in nodes {
        let href = if !node.target_filename.is_empty() { &node.target_filename } else { &node.filename };
        lines.push("  <li>".to_string());
        if !href.is_empty() {
            lines.push(format!("    <a href=\"{}\">{}</a>", attr_escape(href), xml_escape(&node.title)));
        } else {
            lines.push(format!("    <span>{}</span>", xml_escape(&node.title)));
        }
        if !node.children.is_empty() {
            lines.push(render_nav_nodes(&node.children));
        }
        lines.push("  </li>".to_string());
    }
    lines.push("</ol>".to_string());
    lines.join("\n")
}

pub fn build_nav_xhtml(roots: &[Section], title: &str, language: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"{lang}\" lang=\"{lang}\">\n\
<head>\n  <meta charset=\"utf-8\"/>\n  <title>{title} - Contents</title>\n  <link rel=\"stylesheet\" type=\"text/css\" href=\"styles.css\"/>\n</head>\n\
<body>\n  <nav epub:type=\"toc\" id=\"toc\">\n    <h1>Table of Contents</h1>\n{nav}\n  </nav>\n</body>\n</html>\n",
        lang = attr_escape(language),
        title = xml_escape(title),
        nav = render_nav_nodes(roots),
    )
}

fn render_ncx_nodes(nodes: &[Section], play: &mut usize, depth: usize, max_depth: &mut usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    for node in nodes {
        *play += 1;
        let order = *play;
        let src = if !node.target_filename.is_empty() { &node.target_filename } else { &node.filename };
        lines.push(format!("    <navPoint id=\"navpoint-{}\" playOrder=\"{}\">", order, order));
        lines.push(format!("      <navLabel><text>{}</text></navLabel>", xml_escape(&node.title)));
        lines.push(format!("      <content src=\"{}\"/>", attr_escape(src)));
        if !node.children.is_empty() {
            *max_depth = (*max_depth).max(depth + 1);
            lines.push(render_ncx_nodes(&node.children, play, depth + 1, max_depth));
        }
        lines.push("    </navPoint>".to_string());
    }
    lines.join("\n")
}

pub fn build_ncx(roots: &[Section], title: &str, author: &str, identifier: &str, language: &str) -> String {
    let mut play = 0usize;
    let mut max_depth = 1usize;
    let navmap = render_ncx_nodes(roots, &mut play, 1, &mut max_depth);
    let author_xml = if author.is_empty() {
        String::new()
    } else {
        format!("  <docAuthor><text>{}</text></docAuthor>\n", xml_escape(author))
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\" xml:lang=\"{lang}\">\n\
  <head>\n    <meta name=\"dtb:uid\" content=\"{id}\"/>\n    <meta name=\"dtb:depth\" content=\"{depth}\"/>\n    <meta name=\"dtb:totalPageCount\" content=\"0\"/>\n    <meta name=\"dtb:maxPageNumber\" content=\"0\"/>\n  </head>\n\
  <docTitle><text>{title}</text></docTitle>\n{author}  <navMap>\n{navmap}\n  </navMap>\n</ncx>\n",
        lang = attr_escape(language),
        id = attr_escape(identifier),
        depth = max_depth,
        title = xml_escape(title),
        author = author_xml,
        navmap = navmap,
    )
}

pub fn build_opf(
    title: &str,
    author: &str,
    language: &str,
    identifier: &str,
    modified: &str,
    sections: &[Section],
    images: &[ImageEntry],
    cover_filename: Option<&str>,
) -> String {
    let mut manifest: Vec<String> = vec![
        "    <item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>".to_string(),
        "    <item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>".to_string(),
        "    <item id=\"css\" href=\"styles.css\" media-type=\"text/css\"/>".to_string(),
    ];
    for (idx, img) in images.iter().enumerate() {
        let props = if Some(img.filename.as_str()) == cover_filename { " properties=\"cover-image\"" } else { "" };
        manifest.push(format!(
            "    <item id=\"img-{:03}\" href=\"images/{}\" media-type=\"{}\"{}/>",
            idx + 1, attr_escape(&img.filename), attr_escape(&img.media_type), props
        ));
    }
    let mut section_ids: Vec<String> = Vec::new();
    for (idx, sec) in sections.iter().enumerate() {
        let sec_id = if sec.filename == "cover.xhtml" {
            "cover".to_string()
        } else {
            format!("sec-{:03}", idx + 1)
        };
        section_ids.push(sec_id.clone());
        manifest.push(format!(
            "    <item id=\"{}\" href=\"{}\" media-type=\"application/xhtml+xml\"/>",
            sec_id, attr_escape(&sec.filename)
        ));
    }
    let creators = if author.is_empty() {
        String::new()
    } else {
        format!("    <dc:creator>{}</dc:creator>\n", xml_escape(author))
    };
    let spine: Vec<String> = section_ids.iter().map(|id| format!("    <itemref idref=\"{}\"/>", id)).collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"pub-id\" xml:lang=\"{lang}\">\n\
  <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
    <dc:identifier id=\"pub-id\">{id}</dc:identifier>\n\
    <dc:title>{title}</dc:title>\n{creators}    <dc:language>{lang}</dc:language>\n\
    <meta property=\"dcterms:modified\">{modified}</meta>\n  </metadata>\n\
  <manifest>\n{manifest}\n  </manifest>\n\
  <spine toc=\"ncx\">\n{spine}\n  </spine>\n</package>\n",
        lang = attr_escape(language),
        id = xml_escape(identifier),
        title = xml_escape(title),
        creators = creators,
        modified = xml_escape(modified),
        manifest = manifest.join("\n"),
        spine = spine.join("\n"),
    )
}

pub const CONTAINER_XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n\
  <rootfiles>\n    <rootfile full-path=\"OPS/package.opf\" media-type=\"application/oebps-package+xml\"/>\n  </rootfiles>\n</container>\n";

fn fnv64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn deterministic_uuid(seed: &str) -> String {
    let a = fnv64(seed);
    let b = fnv64(&format!("{}:{}", seed, "salt"));
    let bytes = format!("{:016x}{:016x}", a, b);
    // Set UUID version/variant bits on a hex string.
    let mut bvec: Vec<char> = bytes.chars().collect();
    // 8-4-4-4-12
    let s: String = bvec.iter().collect();
    let part1 = &s[0..8];
    let part2 = &s[8..12];
    let mut part3: Vec<char> = s[12..16].chars().collect();
    part3[0] = '4';
    let p3: String = part3.into_iter().collect();
    let mut part4: Vec<char> = s[16..20].chars().collect();
    let variant = match part4[0] {
        '0' | '1' | '2' | '3' | '4' | '5' | '6' | '7' => '8',
        '8' | '9' | 'a' | 'b' => '9',
        'c' | 'd' | 'e' | 'f' => 'a',
        _ => 'b',
    };
    part4[0] = variant;
    let p4: String = part4.into_iter().collect();
    let part5 = &s[20..32];
    let _ = &mut bvec;
    format!("urn:uuid:{}-{}-{}-{}-{}", part1, part2, p3, p4, part5)
}

pub fn normalize_modified(pdf_date: &str) -> String {
    let s = pdf_date.trim().trim_start_matches("D:");
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 4 {
        let y = &digits[0..4];
        let mo = if digits.len() >= 6 { &digits[4..6] } else { "01" };
        let d = if digits.len() >= 8 { &digits[6..8] } else { "01" };
        let hh = if digits.len() >= 10 { &digits[8..10] } else { "00" };
        let mm = if digits.len() >= 12 { &digits[10..12] } else { "00" };
        let ss = if digits.len() >= 14 { &digits[12..14] } else { "00" };
        format!("{}-{}-{}T{}:{}:{}Z", y, mo, d, hh, mm, ss)
    } else {
        "2000-01-01T00:00:00Z".to_string()
    }
}

pub fn write_epub(
    path: &Path,
    info: &DocInfo,
    title: &str,
    author: &str,
    language: &str,
    sections: &[Section],
    roots: &[Section],
    registry: &ImageRegistry,
) -> Result<(), String> {
    let seed = format!("pdf2epub-rs:{}:{}:{}:{}", title, author, info.page_count, sections.len());
    let identifier = deterministic_uuid(&seed);
    let modified = normalize_modified(if info.modified.is_empty() { &info.creation } else { &info.modified });
    let nav_xml = build_nav_xhtml(roots, title, language);
    let ncx_xml = build_ncx(roots, title, author, &identifier, language);
    let opf_xml = build_opf(title, author, language, &identifier, &modified, sections, &registry.entries, registry.cover_filename.as_deref());

    let file = File::create(path).map_err(|e| format!("create epub: {}", e))?;
    let mut zip = ZipWriter::new(file);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file("mimetype", stored).map_err(|e| e.to_string())?;
    zip.write_all(b"application/epub+zip").map_err(|e| e.to_string())?;
    let mut add = |name: &str, data: &[u8]| -> Result<(), String> {
        zip.start_file(name, deflated).map_err(|e| e.to_string())?;
        zip.write_all(data).map_err(|e| e.to_string())?;
        Ok(())
    };
    add("META-INF/container.xml", CONTAINER_XML.as_bytes())?;
    add("OPS/package.opf", opf_xml.as_bytes())?;
    add("OPS/nav.xhtml", nav_xml.as_bytes())?;
    add("OPS/toc.ncx", ncx_xml.as_bytes())?;
    add("OPS/styles.css", CSS.as_bytes())?;
    for sec in sections {
        let xhtml = section_to_xhtml(sec, language);
        add(&format!("OPS/{}", sec.filename), xhtml.as_bytes())?;
    }
    for img in &registry.entries {
        add(&format!("OPS/images/{}", img.filename), &img.data)?;
    }
    zip.finish().map_err(|e| format!("finish epub: {}", e))?;
    Ok(())
}

pub fn slug_for(input: &std::path::Path) -> String {
    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("document");
    slugify(stem, "document")
}

pub fn output_paths(output_dir: &Path, input_pdf: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let slug = slug_for(input_pdf);
    (output_dir.join(format!("{}.md", slug)), output_dir.join(format!("{}.epub", slug)))
}

// Keep Cursor referenced when feature combinations change.
#[allow(dead_code)]
fn _unused_cursor() -> Cursor<Vec<u8>> { Cursor::new(Vec::new()) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_uuid_is_stable_and_uuid_shaped() {
        let a = deterministic_uuid("seed-one");
        let b = deterministic_uuid("seed-one");
        let c = deterministic_uuid("seed-two");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.starts_with("urn:uuid:"));
        let body = a.trim_start_matches("urn:uuid:");
        assert_eq!(body.len(), 36);
        assert_eq!(&body[8..9], "-");
        assert_eq!(&body[13..14], "-");
        assert_eq!(&body[18..19], "-");
        assert_eq!(&body[23..24], "-");
        assert_eq!(&body[14..15], "4", "UUID version nibble");
        assert!(matches!(&body[19..20], "8" | "9" | "a" | "b"), "UUID variant nibble");
    }

    #[test]
    fn normalize_modified_formats_pdf_dates() {
        assert_eq!(normalize_modified("D:20240102030405Z"), "2024-01-02T03:04:05Z");
        assert_eq!(normalize_modified("202112"), "2021-12-01T00:00:00Z");
        assert_eq!(normalize_modified("D:1999"), "1999-01-01T00:00:00Z");
        assert_eq!(normalize_modified(""), "2000-01-01T00:00:00Z");
    }

    #[test]
    fn heading_levels_clamp_to_six() {
        assert_eq!(section_heading_level(0), 1);
        assert_eq!(section_heading_level(2), 3);
        assert_eq!(section_heading_level(5), 6);
        assert_eq!(section_heading_level(99), 6);
    }

    #[test]
    fn nested_list_rendering_in_xhtml_and_markdown() {
        let block = ListBlock {
            ordered: false,
            items: vec![
                ListItem {
                    runs: vec![("Outer".to_string(), false)],
                    children: vec![ListBlock {
                        ordered: true,
                        items: vec![ListItem {
                            runs: vec![("Inner".to_string(), true)],
                            children: vec![],
                        }],
                    }],
                },
                ListItem { runs: vec![("Second".to_string(), false)], children: vec![] },
            ],
        };
        assert_eq!(
            list_to_xhtml(&block),
            "<ul><li>Outer<ol><li><strong>Inner</strong></li></ol></li><li>Second</li></ul>"
        );
        let mut lines = Vec::new();
        list_to_markdown(&block, 0, &mut lines);
        assert_eq!(lines, vec!["- Outer", "  1. **Inner**", "- Second"]);
    }
}
