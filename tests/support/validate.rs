//! Reusable structural validator for every EPUB/Markdown output produced by
//! the tests.  It checks EPUB 3 packaging, XML well-formedness, manifest/spine/
//! nav/NCX consistency, image references, Markdown links and the
//! `conversion-report.json` counts against the rendered XHTML.

use crate::support::harness::{output_paths, read_zip_bytes, slug_for, OpenedEpub};
use regex::Regex;
use roxmltree::{Document as XmlDoc, Node};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

pub struct EpubSummary {
    pub report: Value,
    pub spine_files: Vec<String>,
    pub xhtml: BTreeMap<String, String>,
    pub nav_xhtml: String,
    pub ncx_xml: String,
    pub opf_xml: String,
    pub image_files: Vec<String>,
    pub cover_image: Option<String>,
    pub nav_links: Vec<String>,
    pub ncx_targets: Vec<String>,
    pub total_img_tags: usize,
}

impl EpubSummary {
    pub fn all_xhtml(&self) -> String {
        self.xhtml.values().cloned().collect::<Vec<_>>().join("\n")
    }

    pub fn find_xhtml_containing(&self, needle: &str) -> Option<(String, String)> {
        for (name, text) in &self.xhtml {
            if text.contains(needle) {
                return Some((name.clone(), text.clone()));
            }
        }
        None
    }
}

fn parse_xml<'a>(text: &'a str, label: &str) -> XmlDoc<'a> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    XmlDoc::parse_with_options(text, opts)
        .unwrap_or_else(|e| panic!("{} is not well-formed XML: {}", label, e))
}

fn assert_unique_ids(doc: &XmlDoc, label: &str) {
    let mut seen = HashSet::new();
    for node in doc.descendants().filter(|n| n.is_element()) {
        if let Some(id) = node.attribute("id") {
            assert!(
                seen.insert(id.to_string()),
                "{} has duplicate id attribute {:?}",
                label,
                id
            );
        }
    }
}

fn attr_class_has(node: &Node, class: &str) -> bool {
    node.attribute("class")
        .map(|c| c.split_whitespace().any(|w| w == class))
        .unwrap_or(false)
}

pub fn validate_report(out_dir: &Path, pdf: &Path) -> Value {
    let report_path = out_dir.join("conversion-report.json");
    let text = fs::read_to_string(&report_path)
        .unwrap_or_else(|e| panic!("missing conversion-report.json: {}", e));
    let report: Value = serde_json::from_str(&text).expect("parse conversion-report.json");
    assert!(report.is_object(), "report must be a JSON object");
    assert_eq!(
        report["input"].as_str().and_then(|s| Path::new(s).file_name()).and_then(|s| s.to_str()),
        pdf.file_name().and_then(|s| s.to_str()),
        "report input mismatch"
    );
    assert!(report["total_pdf_pages"].as_u64().unwrap_or(0) >= 1);
    assert!(report["pages"].as_u64().is_some());
    assert!(report["sections"].as_u64().is_some());
    assert!(report["outline_entries"].as_u64().is_some());
    assert!(report["headings"].as_u64().is_some());
    assert!(report["paragraphs"].as_u64().is_some());
    assert!(report["blockquotes"].as_u64().is_some());
    assert!(report["scene_breaks"].as_u64().is_some());
    assert!(report["tables"].as_u64().is_some());
    assert!(report["lists"].as_u64().is_some());
    assert!(report["code_blocks"].as_u64().is_some());
    assert!(report["formulas"].as_u64().is_some());
    assert!(report["image_items"].as_u64().is_some());
    assert!(report["text_chars"].as_u64().is_some());
    assert!(report["images"].as_u64().is_some());
    assert!(report["image_placements"].as_u64().is_some());
    assert!(report["warnings"].is_array(), "warnings must be an array");
    assert!(report["skipped_sections"].is_array());
    assert!(report["title"].is_string());
    assert!(report["author"].is_string());
    assert!(
        matches!(report["language"].as_str(), Some("en" | "fr" | "de" | "es" | "it" | "ja" | "ar" | "he")),
        "unexpected language in report: {:?}",
        report["language"]
    );
    let mode = report["ai_fallback"]["mode"].as_str().unwrap_or("");
    assert!(["never", "auto", "always"].contains(&mode), "bad ai mode {:?}", mode);
    let dur = report["duration_seconds"].as_f64().expect("duration_seconds number");
    assert!(dur.is_finite() && dur >= 0.0, "bad duration {}", dur);
    assert!(report["pdfium_library"].as_str().map(|s| !s.is_empty()).unwrap_or(false));

    // Image files listed in the report exist, match the images directory and
    // are unique.
    let image_list: Vec<String> = report["image_files"]
        .as_array()
        .expect("image_files array")
        .iter()
        .map(|v| v.as_str().expect("image file string").to_string())
        .collect();
    let unique: BTreeSet<&String> = image_list.iter().collect();
    assert_eq!(unique.len(), image_list.len(), "duplicate image_files entries");
    assert_eq!(report["images"].as_u64().unwrap() as usize, image_list.len());
    let manifest_images = image_list.iter().map(|f| format!("images/{}", f)).collect::<HashSet<_>>();
    let images_dir = out_dir.join("images");
    let dir_entries: BTreeSet<String> = fs::read_dir(&images_dir)
        .unwrap_or_else(|e| panic!("read images dir {}: {}", images_dir.display(), e))
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(
        dir_entries,
        image_list.iter().cloned().collect::<BTreeSet<_>>(),
        "images directory files do not match report.image_files"
    );
    for f in &image_list {
        let p = images_dir.join(f);
        let meta = fs::metadata(&p).unwrap_or_else(|e| panic!("missing image {:?}: {}", p, e));
        assert!(meta.len() > 0, "empty image file {:?}", p);
    }
    if let Some(cover) = report["cover_image"].as_str() {
        assert!(image_list.contains(&cover.to_string()), "cover image not in image_files");
    }

    // Output artifacts declared by the report.
    let (md_path, epub_path) = output_paths(out_dir, pdf);
    if report["markdown"].is_string() {
        assert_eq!(report["markdown"].as_str(), md_path.file_name().and_then(|s| s.to_str()));
        assert!(md_path.is_file(), "report says markdown exists but {} is missing", md_path.display());
    } else {
        assert!(report["markdown"].is_null());
        assert!(!md_path.exists(), "epub-only run must not write markdown");
    }
    if report["epub"].is_string() {
        assert_eq!(report["epub"].as_str(), epub_path.file_name().and_then(|s| s.to_str()));
        assert!(epub_path.is_file(), "report says epub exists but {} is missing", epub_path.display());
    } else {
        assert!(report["epub"].is_null());
        assert!(!epub_path.exists(), "markdown-only run must not write epub");
    }
    if let Some(skipped) = report["skipped_sections"].as_array() {
        for s in skipped {
            assert!(s["title"].is_string());
            assert!(s["pages"].is_array());
            assert_eq!(s["reason"].as_str(), Some("contents-entry"));
        }
    }
    let _ = manifest_images;
    report
}

/// Validate Markdown image links and that the Markdown file exists.
pub fn validate_markdown(out_dir: &Path, pdf: &Path, report: &Value) -> Vec<String> {
    if report["markdown"].is_null() {
        return Vec::new();
    }
    let (md_path, _) = output_paths(out_dir, pdf);
    let md = fs::read_to_string(&md_path)
        .unwrap_or_else(|e| panic!("read markdown {}: {}", md_path.display(), e));
    assert!(!md.trim().is_empty(), "markdown output is empty");
    let re = Regex::new(r#"!\[([^\]]*)\]\(([^)\s]+)\)"#).unwrap();
    let mut targets = Vec::new();
    for cap in re.captures_iter(&md) {
        let target = cap.get(2).unwrap().as_str().to_string();
        assert!(!target.starts_with('/') && !target.contains(".."), "bad markdown image link {}", target);
        let full = out_dir.join(&target);
        assert!(full.is_file(), "markdown image link {} does not resolve", target);
        targets.push(target);
    }
    let expected = report["image_placements"].as_u64().unwrap_or(0) as usize;
    assert_eq!(
        targets.len(),
        expected,
        "markdown image links ({}) should equal report.image_placements ({})",
        targets.len(),
        expected
    );
    for t in &targets {
        let name = Path::new(t).file_name().and_then(|s| s.to_str()).unwrap_or("");
        assert!(
            report["image_files"].as_array().unwrap().iter().any(|v| v.as_str() == Some(name)),
            "markdown link {} not in report.image_files",
            t
        );
    }
    targets
}

/// Full EPUB 3 validation.  `expect_cover` must match whether page 1 has an
/// image (and therefore whether the OPF carries a `cover-image` property).
pub fn validate_epub(
    out_dir: &Path,
    pdf: &Path,
    report: &Value,
    expect_cover: bool,
) -> EpubSummary {
    let stem = slug_for(pdf);
    let epub_path = out_dir.join(format!("{}.epub", stem));
    let file = fs::File::open(&epub_path)
        .unwrap_or_else(|e| panic!("open epub {}: {}", epub_path.display(), e));
    let mut zip = zip::ZipArchive::new(file).expect("zip archive");
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().to_string())
        .collect();
    assert_eq!(
        names.first().map(|s| s.as_str()),
        Some("mimetype"),
        "mimetype must be the first zip entry"
    );
    {
        let first = zip.by_index_raw(0).unwrap();
        assert_eq!(
            first.compression(),
            zip::CompressionMethod::Stored,
            "mimetype must be stored uncompressed"
        );
    }
    let mime = read_zip_bytes(&mut zip, "mimetype").expect("mimetype entry");
    assert_eq!(mime.as_slice(), b"application/epub+zip");

    let mut helper = OpenedEpub { names: names.clone(), archive: zip };

    // Read all textual XML-ish entries and ensure every one parses.
    let mut xml_texts: BTreeMap<String, String> = BTreeMap::new();
    for name in helper.names.clone() {
        if name.ends_with(".xml")
            || name.ends_with(".opf")
            || name.ends_with(".ncx")
            || name.ends_with(".xhtml")
        {
            let text = helper.text(&name);
            let doc = parse_xml(&text, &name);
            assert_unique_ids(&doc, &name);
            xml_texts.insert(name, text);
        }
    }

    // container.xml
    let container = xml_texts
        .get("META-INF/container.xml")
        .expect("META-INF/container.xml missing");
    let cdoc = parse_xml(container, "container.xml");
    let rootfile = cdoc
        .descendants()
        .find(|n| n.tag_name().name() == "rootfile")
        .expect("container rootfile");
    assert_eq!(rootfile.attribute("full-path"), Some("OPS/package.opf"));
    assert_eq!(rootfile.attribute("media-type"), Some("application/oebps-package+xml"));

    // OPF package metadata / manifest / spine.
    let opf = xml_texts.get("OPS/package.opf").expect("OPS/package.opf missing");
    let odoc = parse_xml(opf, "package.opf");
    let pkg = odoc.root_element();
    assert_eq!(pkg.tag_name().name(), "package");
    assert_eq!(pkg.attribute("version"), Some("3.0"), "must be EPUB 3 package");
    let uid_attr = pkg.attribute("unique-identifier").expect("unique-identifier attr");
    let id_node = odoc
        .descendants()
        .find(|n| n.is_element() && n.attribute("id") == Some(uid_attr))
        .expect("unique-identifier element");
    let identifier = id_node.text().unwrap_or("").trim().to_string();
    assert!(!identifier.is_empty(), "identifier must not be empty");
    let title = odoc
        .descendants()
        .find(|n| n.tag_name().name() == "title")
        .and_then(|n| n.text())
        .expect("dc:title");
    assert_eq!(title, report["title"].as_str().unwrap(), "OPF title mismatch");
    let language = odoc
        .descendants()
        .find(|n| n.tag_name().name() == "language")
        .and_then(|n| n.text())
        .expect("dc:language");
    assert_eq!(language, report["language"].as_str().unwrap(), "OPF language mismatch");
    assert_eq!(
        pkg.attribute(("http://www.w3.org/XML/1998/namespace", "lang")),
        Some(language),
        "OPF xml:lang mismatch"
    );
    let creator = odoc
        .descendants()
        .find(|n| n.tag_name().name() == "creator")
        .and_then(|n| n.text())
        .unwrap_or("");
    assert_eq!(creator, report["author"].as_str().unwrap(), "OPF creator mismatch");
    let modified = odoc
        .descendants()
        .find(|n| n.attribute("property") == Some("dcterms:modified"))
        .and_then(|n| n.text())
        .expect("dcterms:modified");
    assert!(
        modified.len() == 20 && modified.ends_with('Z') && modified.as_bytes()[10] == b'T',
        "bad dcterms:modified {:?}",
        modified
    );

    let manifest_items: Vec<Node> = odoc
        .descendants()
        .filter(|n| {
            n.tag_name().name() == "item"
                && n.parent().map(|p| p.tag_name().name()) == Some("manifest")
        })
        .collect();
    assert!(!manifest_items.is_empty(), "empty manifest");
    let mut id_to_href: HashMap<String, String> = HashMap::new();
    let mut href_to_id: HashMap<String, String> = HashMap::new();
    let mut href_to_media: HashMap<String, String> = HashMap::new();
    let mut nav_href: Option<String> = None;
    let mut ncx_id: Option<String> = None;
    let mut ncx_href: Option<String> = None;
    let mut cover_items: Vec<String> = Vec::new();
    let mut manifest_images: BTreeSet<String> = BTreeSet::new();
    for item in &manifest_items {
        let id = item.attribute("id").expect("manifest item id").to_string();
        let href = item.attribute("href").expect("manifest item href").to_string();
        let media = item.attribute("media-type").expect("manifest media-type").to_string();
        assert!(
            id_to_href.insert(id.clone(), href.clone()).is_none(),
            "duplicate manifest id {}",
            id
        );
        assert!(
            href_to_id.insert(href.clone(), id.clone()).is_none(),
            "duplicate manifest href {}",
            href
        );
        href_to_media.insert(href.clone(), media.clone());
        let full = format!("OPS/{}", href);
        assert!(
            helper.names.contains(&full),
            "manifest href {} missing from zip",
            full
        );
        let props: Vec<&str> = item.attribute("properties").unwrap_or("").split_whitespace().collect();
        if props.contains(&"nav") {
            assert!(nav_href.is_none(), "multiple nav manifest items");
            nav_href = Some(href.clone());
            assert_eq!(media, "application/xhtml+xml");
        }
        if props.contains(&"cover-image") {
            cover_items.push(href.clone());
        }
        if media == "application/x-dtbncx+xml" {
            ncx_id = Some(id.clone());
            ncx_href = Some(href.clone());
        }
        if media.starts_with("image/") {
            manifest_images.insert(href.clone());
        }
    }
    let cover_image = report["cover_image"].as_str().map(|s| s.to_string());
    assert_eq!(
        cover_items.len(),
        if expect_cover { 1 } else { 0 },
        "unexpected cover-image manifest items: {:?}",
        cover_items
    );
    if expect_cover {
        assert_eq!(
            cover_items[0],
            format!("images/{}", cover_image.as_ref().expect("report cover_image")),
            "cover-image property points at wrong image"
        );
    } else {
        assert!(cover_image.is_none(), "unexpected report cover_image {:?}", cover_image);
    }
    let report_images: BTreeSet<String> = report["image_files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| format!("images/{}", v.as_str().unwrap()))
        .collect();
    assert_eq!(
        manifest_images, report_images,
        "manifest image items differ from report image_files"
    );
    // Every image in the zip should be in the manifest.
    let zip_images: BTreeSet<String> = helper
        .names
        .iter()
        .filter(|n| n.starts_with("OPS/images/"))
        .map(|n| n.trim_start_matches("OPS/").to_string())
        .collect();
    assert_eq!(zip_images, manifest_images, "zip image files differ from manifest image items");

    let spine_nodes: Vec<Node> = odoc
        .descendants()
        .filter(|n| {
            n.tag_name().name() == "itemref"
                && n.parent().map(|p| p.tag_name().name()) == Some("spine")
        })
        .collect();
    assert!(!spine_nodes.is_empty(), "empty spine");
    let spine_el = odoc
        .descendants()
        .find(|n| n.tag_name().name() == "spine" && n.parent().map(|p| p.tag_name().name()) == Some("package"))
        .expect("spine element");
    assert_eq!(
        spine_el.attribute("toc"),
        ncx_id.as_deref(),
        "spine toc should reference the NCX manifest item"
    );
    let mut spine_files: Vec<String> = Vec::new();
    let mut spine_hrefs: Vec<String> = Vec::new();
    for ir in &spine_nodes {
        let idref = ir.attribute("idref").expect("itemref idref");
        let href = id_to_href
            .get(idref)
            .unwrap_or_else(|| panic!("spine idref {} not in manifest", idref));
        assert_eq!(
            href_to_media.get(href).map(|s| s.as_str()),
            Some("application/xhtml+xml"),
            "spine item {} is not XHTML",
            href
        );
        assert!(
            !spine_files.contains(href),
            "duplicate spine content file {}",
            href
        );
        spine_files.push(href.clone());
        spine_hrefs.push(href.clone());
    }
    assert_eq!(
        report["sections"].as_u64().unwrap() as usize,
        spine_files.len(),
        "report.sections must equal spine length"
    );

    // Validate each spine XHTML document and gather counts.
    let mut xhtml_texts: BTreeMap<String, String> = BTreeMap::new();
    let mut headings = 0usize;
    let mut paragraphs = 0usize;
    let mut tables = 0usize;
    let mut blockquotes = 0usize;
    let mut scene_breaks = 0usize;
    let mut code_blocks = 0usize;
    let mut lists = 0usize;
    let mut formulas = 0usize;
    let mut image_items = 0usize;
    let mut total_img_tags = 0usize;
    for href in &spine_files {
        let full = format!("OPS/{}", href);
        let text = xml_texts
            .get(&full)
            .unwrap_or_else(|| panic!("spine XHTML {} missing", full))
            .clone();
        let doc = parse_xml(&text, &full);
        let root = doc.root_element();
        assert_eq!(root.tag_name().name(), "html");
        let lang = root
            .attribute(("http://www.w3.org/XML/1998/namespace", "lang"))
            .or_else(|| root.attribute("lang"));
        assert_eq!(lang, Some(report["language"].as_str().unwrap()), "{} lang attr", full);
        let head = root
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "head")
            .unwrap_or_else(|| panic!("{} missing head", full));
        let title_el = head
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "title")
            .unwrap_or_else(|| panic!("{} missing title", full));
        assert!(
            title_el.text().map(|t| !t.trim().is_empty()).unwrap_or(false),
            "{} empty title",
            full
        );
        let body = root
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "body")
            .unwrap_or_else(|| panic!("{} missing body", full));

        // No empty content documents: at least one element with visible text,
        // image, table, or formula figure.
        let has_content = body.children().any(|c| {
            if !c.is_element() {
                return false;
            }
            let text_present = c.descendants().any(|d| {
                d.is_text() && d.text().map(|t| !t.trim().is_empty()).unwrap_or(false)
            });
            let media_present = c
                .descendants()
                .any(|d| d.is_element() && matches!(d.tag_name().name(), "img" | "table"));
            text_present || media_present
        });
        assert!(has_content, "{} has empty body", full);

        for n in doc.descendants() {
            if !n.is_element() {
                continue;
            }
            match n.tag_name().name() {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => headings += 1,
                "p" if n.parent() == Some(body) && n.attribute("class").is_none() => paragraphs += 1,
                "table" => tables += 1,
                "blockquote" => blockquotes += 1,
                "p" if n.attribute("class") == Some("scene") => scene_breaks += 1,
                "pre" => code_blocks += 1,
                "ul" | "ol" => lists += 1,
                "figure" if attr_class_has(&n, "formula") => formulas += 1,
                "figure" if !attr_class_has(&n, "formula")
                    && n.descendants().any(|d| d.is_element() && d.tag_name().name() == "img") =>
                {
                    image_items += 1;
                }
                "img" => {
                    let src = n.attribute("src").unwrap_or_else(|| panic!("{} img missing src", full));
                    assert!(!src.starts_with('/') && !src.contains(".."), "{} bad img src {}", full, src);
                    let target = format!("OPS/{}", src);
                    assert!(helper.names.contains(&target), "{} references missing image {}", full, target);
                    assert!(
                        manifest_images.contains(src),
                        "{} image {} not in manifest",
                        full,
                        src
                    );
                    assert!(n.attribute("alt").is_some(), "{} img missing alt", full);
                    total_img_tags += 1;
                }
                _ => {}
            }
        }
        xhtml_texts.insert(href.clone(), text);
    }
    assert_eq!(headings, report["headings"].as_u64().unwrap() as usize, "headings count mismatch");
    assert_eq!(paragraphs, report["paragraphs"].as_u64().unwrap() as usize, "paragraphs count mismatch");
    assert_eq!(tables, report["tables"].as_u64().unwrap() as usize, "tables count mismatch");
    assert_eq!(blockquotes, report["blockquotes"].as_u64().unwrap() as usize, "blockquotes count mismatch");
    assert_eq!(scene_breaks, report["scene_breaks"].as_u64().unwrap() as usize, "scene_breaks count mismatch");
    assert_eq!(code_blocks, report["code_blocks"].as_u64().unwrap() as usize, "code_blocks count mismatch");
    assert_eq!(lists, report["lists"].as_u64().unwrap() as usize, "lists count mismatch");
    assert_eq!(formulas, report["formulas"].as_u64().unwrap() as usize, "formulas count mismatch");
    assert_eq!(image_items, report["image_items"].as_u64().unwrap() as usize, "image_items count mismatch");
    assert_eq!(
        total_img_tags,
        report["image_placements"].as_u64().unwrap() as usize,
        "image placements count mismatch"
    );
    assert_eq!(
        image_items + formulas,
        total_img_tags,
        "every image placement should belong to an image or formula item"
    );

    // Navigation document.
    let nav_name = format!("OPS/{}", nav_href.expect("nav manifest item"));
    let nav_xhtml = xml_texts.get(&nav_name).expect("nav.xhtml").clone();
    let nav_doc = parse_xml(&nav_xhtml, &nav_name);
    let nav_el = nav_doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "nav")
        .expect("nav element");
    assert_eq!(
        nav_el.attribute(("http://www.idpf.org/2007/ops", "type")),
        Some("toc"),
        "nav must have epub:type=toc"
    );
    let nav_root = nav_doc.root_element();
    assert_eq!(
        nav_root.attribute(("http://www.w3.org/XML/1998/namespace", "lang")),
        Some(report["language"].as_str().unwrap()),
        "nav xml:lang"
    );
    let mut nav_links: Vec<String> = Vec::new();
    for a in nav_doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "a") {
        let href = a.attribute("href").expect("nav link href").to_string();
        let file_part = href.split('#').next().unwrap_or("");
        let target = format!("OPS/{}", file_part);
        assert!(helper.names.contains(&target), "nav link {} does not resolve", href);
        assert!(
            spine_hrefs.contains(&file_part.to_string()),
            "nav link {} targets a file that is not in the spine",
            href
        );
        assert!(
            a.text().map(|t| !t.trim().is_empty()).unwrap_or(false),
            "nav link {} has empty label",
            href
        );
        nav_links.push(href);
    }
    assert!(!nav_links.is_empty(), "nav has no links");
    for href in &spine_hrefs {
        assert!(
            nav_links.iter().any(|l| l.split('#').next() == Some(href.as_str())),
            "spine file {} is not reachable from the nav",
            href
        );
    }

    // NCX.
    let ncx_name = format!("OPS/{}", ncx_href.expect("ncx manifest item"));
    let ncx_xml = xml_texts.get(&ncx_name).expect("toc.ncx").clone();
    let ncx_doc = parse_xml(&ncx_xml, &ncx_name);
    let ncx_root = ncx_doc.root_element();
    assert_eq!(ncx_root.tag_name().name(), "ncx");
    let ncx_title = ncx_doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "docTitle")
        .and_then(|n| n.descendants().find(|d| d.tag_name().name() == "text"))
        .and_then(|n| n.text())
        .expect("ncx docTitle");
    assert_eq!(ncx_title, report["title"].as_str().unwrap(), "NCX docTitle mismatch");
    let uid_meta = ncx_doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "meta" && n.attribute("name") == Some("dtb:uid"))
        .and_then(|n| n.attribute("content"));
    assert_eq!(uid_meta, Some(identifier.as_str()), "NCX dtb:uid mismatch");
    let nav_points: Vec<Node> = ncx_doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "navPoint")
        .collect();
    assert_eq!(nav_points.len(), nav_links.len(), "NCX navPoint count must match nav links");
    let mut play_orders = HashSet::new();
    let mut ncx_targets: Vec<String> = Vec::new();
    for (i, np) in nav_points.iter().enumerate() {
        let order = np.attribute("playOrder").expect("navPoint playOrder");
        assert!(play_orders.insert(order.to_string()), "duplicate playOrder {}", order);
        assert_eq!(order, (i + 1).to_string(), "playOrder should be sequential in document order");
        let label = np
            .children()
            .find(|c| c.is_element() && c.tag_name().name() == "navLabel")
            .and_then(|n| n.descendants().find(|d| d.tag_name().name() == "text"))
            .and_then(|n| n.text())
            .unwrap_or("");
        assert!(!label.trim().is_empty(), "NCX navPoint has empty label");
        let content = np
            .children()
            .find(|c| c.is_element() && c.tag_name().name() == "content")
            .expect("navPoint content");
        let src = content.attribute("src").expect("content src").to_string();
        let file_part = src.split('#').next().unwrap_or("");
        let target = format!("OPS/{}", file_part);
        assert!(helper.names.contains(&target), "NCX content src {} does not resolve", src);
        assert!(spine_hrefs.contains(&file_part.to_string()), "NCX src {} not in spine", src);
        ncx_targets.push(src);
    }
    assert_eq!(
        nav_links, ncx_targets,
        "NCX entries must match nav.xhtml entries in order"
    );

    // Markdown output, if produced, must have resolving image links matching
    // the rendered XHTML placements.
    if !report["markdown"].is_null() {
        let md_targets = validate_markdown(out_dir, pdf, report);
        assert_eq!(
            md_targets.len(),
            total_img_tags,
            "markdown image links should match XHTML image tags"
        );
    }

    EpubSummary {
        report: report.clone(),
        spine_files,
        xhtml: xhtml_texts,
        nav_xhtml,
        ncx_xml,
        opf_xml: opf.clone(),
        image_files: report["image_files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect(),
        cover_image,
        nav_links,
        ncx_targets,
        total_img_tags,
    }
}

/// Validate everything: report, Markdown (when written) and EPUB (when written).
/// Use this only for runs that produce an EPUB.
pub fn validate_outputs(out_dir: &Path, pdf: &Path, expect_cover: bool) -> EpubSummary {
    let report = validate_report(out_dir, pdf);
    assert!(report["epub"].is_string(), "expected EPUB output");
    let summary = validate_epub(out_dir, pdf, &report, expect_cover);
    validate_markdown(out_dir, pdf, &report);
    summary
}
