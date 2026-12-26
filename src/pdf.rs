// PDFium-based extraction: outline, metadata, text lines, images, paths, rendering.

use crate::model::*;
use crate::text::{collapse_ws, normalize_text, normalize_title};
use image::{ImageFormat, DynamicImage};
use pdfium_render::prelude::*;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub struct RawChar {
    pub ch: char,
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
    pub baseline: f32,
    pub size: f32,
    pub bold: bool,
    pub mono: bool,
    pub math: bool,
}

#[derive(Clone, Debug)]
pub struct PathInfo {
    pub bbox: Bbox,
}

/// PDFium shared-library file names for an operating-system identifier
/// (`linux`, `macos`/`darwin`, `windows`).
pub fn pdfium_lib_names_for_os(os: &str) -> &'static [&'static str] {
    match os {
        "windows" => &["pdfium.dll"],
        "macos" | "darwin" => &["libpdfium.dylib"],
        _ => &["libpdfium.so"],
    }
}

/// PDFium shared-library file names for the platform this binary targets.
pub fn platform_pdfium_lib_names() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        pdfium_lib_names_for_os("windows")
    } else if cfg!(target_os = "macos") {
        pdfium_lib_names_for_os("macos")
    } else {
        pdfium_lib_names_for_os("linux")
    }
}

/// Ordered search path for PDFium shared libraries, relative to the current
/// directory unless an absolute base (executable directory or manifest
/// directory) is supplied.
fn pdfium_lib_candidates(
    names: &[&str],
    env_path: Option<&Path>,
    exe_dir: Option<&Path>,
    manifest_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = env_path {
        if !path.as_os_str().is_empty() {
            candidates.push(path.to_path_buf());
        }
    }
    for name in names {
        candidates.push(PathBuf::from("vendor/pdfium/lib").join(name));
        candidates.push(PathBuf::from("vendor/pdfium").join(name));
        candidates.push(PathBuf::from(name));
    }
    if let Some(dir) = exe_dir {
        for name in names {
            candidates.push(dir.join(name));
        }
        for name in names {
            candidates.push(dir.join("vendor/pdfium/lib").join(name));
            candidates.push(dir.join("../vendor/pdfium/lib").join(name));
            candidates.push(dir.join("../../vendor/pdfium/lib").join(name));
        }
    }
    if let Some(dir) = manifest_dir {
        for name in names {
            candidates.push(dir.join("vendor/pdfium/lib").join(name));
            candidates.push(dir.join("vendor/pdfium").join(name));
        }
    }
    candidates
}

fn first_existing_file(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| p.is_file()).cloned()
}

pub fn locate_pdfium_lib(cli_arg: Option<&str>) -> Result<PathBuf, String> {
    locate_pdfium_lib_with_options(cli_arg, false)
}

/// Locate PDFium in strict precedence order:
/// 1. explicit `--pdfium-lib PATH`, 2. explicit `PDFIUM_PATH`, 3. bundled
/// library beside the executable, 4. vendored source-tree paths, 5. verified
/// per-user cache, 6. pinned automatic download, then 7. a clear error.
///
/// Explicit paths never trigger a download or fall back to another location.
pub fn locate_pdfium_lib_with_options(
    cli_arg: Option<&str>,
    no_download: bool,
) -> Result<PathBuf, String> {
    // 1. An explicit --pdfium-lib path must exist: silently falling back to a
    // different library or downloading would hide configuration mistakes.
    if let Some(p) = cli_arg {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "PDFium library not found at --pdfium-lib path: {} (explicit paths are never auto-downloaded; fix the path or use a local file with PDFIUM_PATH)",
            path.display()
        ));
    }

    // 2. PDFIUM_PATH has the same explicit semantics: invalid path is an
    // error and never triggers automatic download.
    if let Ok(raw) = std::env::var("PDFIUM_PATH") {
        if !raw.trim().is_empty() {
            let path = PathBuf::from(raw);
            if path.is_file() {
                return Ok(path);
            }
            return Err(format!(
                "PDFium library not found at PDFIUM_PATH path: {} (explicit paths are never auto-downloaded; fix or unset PDFIUM_PATH to use a bundled/vendored library, the cache, or automatic download)",
                path.display()
            ));
        }
    }

    let names = platform_pdfium_lib_names();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));

    // 3. Bundled release archives place the library beside the executable;
    // this always wins over the cache and never touches the network.
    if let Some(dir) = exe_dir.as_deref() {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    // 4. Vendored source-tree locations (plus legacy rust/vendor paths).
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut candidates: Vec<PathBuf> = Vec::new();
    for name in names {
        candidates.push(PathBuf::from("vendor/pdfium/lib").join(name));
        candidates.push(PathBuf::from("vendor/pdfium").join(name));
        candidates.push(PathBuf::from("rust/vendor/pdfium/lib").join(name));
        candidates.push(manifest_dir.join("vendor/pdfium/lib").join(name));
        candidates.push(manifest_dir.join("vendor/pdfium").join(name));
        candidates.push(manifest_dir.join("rust/vendor/pdfium/lib").join(name));
        if let Some(dir) = exe_dir.as_deref() {
            candidates.push(dir.join("vendor/pdfium/lib").join(name));
            candidates.push(dir.join("../vendor/pdfium/lib").join(name));
            candidates.push(dir.join("../../vendor/pdfium/lib").join(name));
        }
        candidates.push(PathBuf::from(name));
    }
    if let Some(found) = first_existing_file(&candidates) {
        return Ok(found);
    }

    // 5-7. Verified per-user cache, pinned automatic download (unless opted
    // out), or a clear error with cache path and actionable instructions.
    match crate::pdfium_fetch::ensure_cached_pdfium_for_host(no_download) {
        Ok(path) => Ok(path),
        Err(e) => Err(format!(
            "{}. Local library search also tried: {}",
            e,
            candidates
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

pub fn doc_info(doc: &PdfDocument) -> DocInfo {
    let meta = doc.metadata();
    let get = |tag: PdfDocumentMetadataTagType| -> String {
        meta.get(tag).map(|v| v.value().to_string()).unwrap_or_default()
    };
    DocInfo {
        title: get(PdfDocumentMetadataTagType::Title),
        author: get(PdfDocumentMetadataTagType::Author),
        modified: get(PdfDocumentMetadataTagType::ModificationDate),
        creation: get(PdfDocumentMetadataTagType::CreationDate),
        page_count: doc.pages().len() as usize,
    }
}

pub fn outline_entries(doc: &PdfDocument) -> Vec<OutlineEntry> {
    fn walk(b: &PdfBookmark, depth: usize, out: &mut Vec<OutlineEntry>) {
        let title = b.title().unwrap_or_default().trim().to_string();
        if !title.is_empty() {
            let page = b
                .destination()
                .and_then(|d| d.page_index().ok())
                .map(|idx| idx as usize + 1)
                .unwrap_or(1);
            out.push(OutlineEntry { level: depth, title, page });
        }
        let mut child = b.first_child();
        while let Some(c) = child {
            walk(&c, depth + 1, out);
            child = c.next_sibling();
        }
    }
    let mut out = Vec::new();
    let mut cur = doc.bookmarks().root();
    while let Some(b) = cur {
        walk(&b, 1, &mut out);
        cur = b.next_sibling();
    }
    out
}

fn is_bold_font(name: &str, weight: Option<PdfFontWeight>) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.contains("bold") || lower.contains("black") || lower.contains("heavy") || lower.contains("semibold") || lower.contains("demibold") {
        return true;
    }
    match weight {
        Some(PdfFontWeight::Weight600)
        | Some(PdfFontWeight::Weight700Bold)
        | Some(PdfFontWeight::Weight800)
        | Some(PdfFontWeight::Weight900) => true,
        Some(PdfFontWeight::Custom(v)) if v >= 350 => true,
        _ => false,
    }
}

fn is_mono_font(name: &str, fixed_pitch: bool) -> bool {
    if fixed_pitch { return true; }
    let lower = name.to_ascii_lowercase();
    lower.contains("mono") || lower.contains("courier") || lower.contains("consolas")
        || lower.contains("menlo") || lower.contains("fixed") || lower.contains("code")
        || lower.contains("typewriter")
}

fn is_math_font(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("math") || lower.contains("symbol") || lower.contains("cmsy")
        || lower.contains("cmmi") || lower.contains("cmex") || lower.contains("stix")
        || lower.contains("mt extra")
}

fn extract_chars(page: &PdfPage, page_index: usize, page_height: f32) -> Result<Vec<RawChar>, String> {
    let text = page.text().map_err(|e| format!("page {} text: {:?}", page_index + 1, e))?;
    let chars = text.chars();
    let n = chars.len() as i32;
    let mut out = Vec::with_capacity(n.max(0) as usize);
    // Cache font info by a tiny key? PDFium doesn't expose font ids through the
    // high-level char API; call per char. This is still fast in release builds.
    for i in 0..n {
        let c = match chars.get(i as usize) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let mut ch = match c.unicode_char() {
            Some(ch) => ch,
            None => continue,
        };
        // PDFium marks a line-ending hyphen with the internal U+0002 marker.
        if ch == '\u{2}' {
            ch = '-';
        }
        if ch == '\r' || ch == '\n' || ch == '\u{feff}' || ch == '\u{0}' {
            continue;
        }
        let generated = c.is_generated().unwrap_or(false);
        if generated && ch.is_control() {
            continue;
        }
        let font_name = c.font_name();
        let lower_name = font_name.to_ascii_lowercase();
        let size = c.scaled_font_size().value;
        if !size.is_finite() || size <= 0.05 {
            continue;
        }
        let weight = c.font_weight();
        let bold = is_bold_font(&font_name, weight);
        let fixed = if lower_name.contains("mono") || lower_name.contains("courier") || lower_name.contains("consolas") || lower_name.contains("menlo") || lower_name.contains("code") {
            true
        } else {
            c.font_is_fixed_pitch()
        };
        let mono = is_mono_font(&font_name, fixed);
        let math = is_math_font(&font_name) || (ch != ' ' && crate::text::is_math_char(ch));

        let bounds = c.tight_bounds().ok();
        let origin = c.origin().ok();
        let (bx0, bx1, by_bottom, by_top) = if let Some(r) = bounds {
            (r.left().value, r.right().value, r.bottom().value, r.top().value)
        } else if let Some((ox, oy)) = origin {
            (ox.value, ox.value + size * 0.4, oy.value, oy.value + size * 0.7)
        } else {
            continue;
        };
        let (ox_val, oy_val) = if let Some((ox, oy)) = origin {
            (ox.value, oy.value)
        } else {
            (bx0, if ch.is_whitespace() { by_bottom.max(by_top) } else { by_bottom })
        };
        let x0 = bx0;
        let mut x1 = bx1;
        if x1 <= x0 + 0.01 {
            x1 = x0 + if ch.is_whitespace() { size * 0.25 } else { size * 0.35 };
        }
        let top_y = page_height - by_top;
        let bottom_y = page_height - by_bottom;
        let (y0, y1) = if top_y <= bottom_y { (top_y, bottom_y) } else { (bottom_y, top_y) };
        let baseline = page_height - oy_val;
        let _ = ox_val;
        out.push(RawChar { ch, x0, x1, y0, y1, baseline, size, bold, mono, math });
    }
    Ok(out)
}

fn build_lines_from_chars(mut chars: Vec<RawChar>, page_index: usize) -> Vec<Line> {
    if chars.is_empty() {
        return Vec::new();
    }
    // Sort by baseline then x; cluster into baseline bands.
    chars.sort_by(|a, b| a.baseline.partial_cmp(&b.baseline).unwrap_or(std::cmp::Ordering::Equal)
        .then(a.x0.partial_cmp(&b.x0).unwrap_or(std::cmp::Ordering::Equal)));
    let mut bands: Vec<Vec<RawChar>> = Vec::new();
    let mut cur: Vec<RawChar> = Vec::new();
    let mut cur_base = 0.0f32;
    let mut cur_size = 12.0f32;
    for rc in chars {
        if cur.is_empty() {
            cur_base = rc.baseline;
            cur_size = rc.size;
            cur.push(rc);
            continue;
        }
        let tol = (0.16 * cur_size.max(rc.size)).max(1.8);
        if (rc.baseline - cur_base).abs() <= tol {
            cur.push(rc);
        } else {
            bands.push(std::mem::take(&mut cur));
            cur_base = rc.baseline;
            cur_size = rc.size;
            cur.push(rc);
        }
    }
    if !cur.is_empty() { bands.push(cur); }

    let mut lines: Vec<Line> = Vec::new();
    for mut band in bands {
        band.sort_by(|a, b| a.x0.partial_cmp(&b.x0).unwrap_or(std::cmp::Ordering::Equal));
        let mut fragments: Vec<Vec<RawChar>> = Vec::new();
        let mut frag: Vec<RawChar> = Vec::new();
        let mut prev_x1 = 0.0f32;
        let mut prev_size = 12.0f32;
        let mut prev_space = true;
        for rc in band {
            let is_space = rc.ch.is_whitespace();
            if frag.is_empty() {
                prev_x1 = rc.x1;
                prev_size = rc.size;
                prev_space = is_space;
                frag.push(rc);
                continue;
            }
            let gap = rc.x0 - prev_x1;
            let split_thresh = (1.35 * rc.size.max(prev_size)).max(10.0);
            let size_jump = !is_space && !prev_space && (rc.size > 2.2 * prev_size || prev_size > 2.2 * rc.size);
            if gap > split_thresh || size_jump {
                fragments.push(std::mem::take(&mut frag));
                frag.push(rc);
            } else {
                frag.push(rc);
            }
            prev_x1 = rc.x1;
            if !is_space {
                prev_size = rc.size;
            }
            prev_space = is_space;
        }
        if !frag.is_empty() { fragments.push(frag); }

        for fragment in fragments {
            if let Some(line) = make_line(fragment, page_index) {
                lines.push(line);
            }
        }
    }
    lines.sort_by(|a, b| {
        a.y0.partial_cmp(&b.y0).unwrap_or(std::cmp::Ordering::Equal)
            .then(a.x0.partial_cmp(&b.x0).unwrap_or(std::cmp::Ordering::Equal))
    });
    lines
}

fn make_line(fragment: Vec<RawChar>, page_index: usize) -> Option<Line> {
    let mut spans: Vec<Span> = Vec::new();
    let mut x0 = f32::INFINITY;
    let mut y0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    let mut y1 = f32::NEG_INFINITY;
    let mut weighted_size = 0.0f32;
    let mut weight_count = 0usize;
    let mut max_size = 0.0f32;
    let mut baseline_sum = 0.0f32;
    let mut mono_count = 0usize;
    let mut math_count = 0usize;
    let mut non_space_count = 0usize;
    let mut started = false;
    let mut pending_space = false;
    let has_explicit_space = fragment.iter().any(|rc| rc.ch.is_whitespace());
    let mut last_x1 = f32::NAN;
    let mut last_size = 0.0f32;
    let mut first_bold = false;
    // A discretionary soft hyphen at the end of a line renders as a visible
    // hyphen at the break; mid-line soft hyphens are later removed by
    // normalization.  Convert only the trailing one so de-hyphenation joins
    // it correctly without leaving a space.
    let last_nonspace = fragment.iter().rposition(|rc| !rc.ch.is_whitespace());

    for (rc_idx, rc) in fragment.iter().enumerate() {
        x0 = x0.min(rc.x0);
        y0 = y0.min(rc.y0);
        x1 = x1.max(rc.x1);
        y1 = y1.max(rc.y1);
        baseline_sum += rc.baseline;
        max_size = max_size.max(rc.size);
        let is_space = rc.ch.is_whitespace();
        if !is_space {
            weighted_size += rc.size;
            weight_count += 1;
            non_space_count += 1;
            if rc.bold { first_bold = first_bold || !started; }
            if rc.mono { mono_count += 1; }
            if rc.math { math_count += 1; }
        }
        if is_space {
            if started {
                pending_space = true;
            }
            last_x1 = rc.x1;
            last_size = rc.size;
            continue;
        }
        // Insert a space when PDFium has no explicit space character but there
        // is a clear horizontal gap (common in some PDF producers).
        if started && pending_space {
            push_span_char(&mut spans, ' ', rc.size, false, false, false);
            pending_space = false;
        } else if !has_explicit_space && started && !last_x1.is_nan() {
            let gap = rc.x0 - last_x1;
            let space_thresh = (0.28 * rc.size.max(last_size)).max(1.0);
            if gap > space_thresh {
                push_span_char(&mut spans, ' ', rc.size, false, false, false);
            }
        }
        let ch = if Some(rc_idx) == last_nonspace && rc.ch == '\u{00AD}' {
            '-'
        } else {
            rc.ch
        };
        push_span_char(&mut spans, ch, rc.size, rc.bold, rc.mono, rc.math);
        started = true;
        last_x1 = rc.x1;
        last_size = rc.size;
    }
    if !started || non_space_count == 0 {
        return None;
    }
    let runs = crate::text::spans_to_runs(&spans);
    let text = crate::text::runs_text(&runs);
    if text.is_empty() {
        return None;
    }
    let n = fragment.len().max(1) as f32;
    let size = if weight_count > 0 { weighted_size / weight_count as f32 } else { max_size };
    let mono = mono_count as f32 >= 0.6 * non_space_count as f32;
    let math = math_count as f32 >= 0.35 * non_space_count as f32;
    Some(Line {
        page: page_index,
        x0,
        y0,
        x1,
        y1,
        baseline: baseline_sum / n,
        spans,
        text,
        size,
        max_size,
        bold_start: first_bold,
        mono,
        math,
        flags: LineFlags::default(),
    })
}

fn push_span_char(spans: &mut Vec<Span>, ch: char, size: f32, bold: bool, mono: bool, math: bool) {
    if let Some(last) = spans.last_mut() {
        if (last.size - size).abs() <= 0.15 && last.bold == bold && last.mono == mono && last.math == math {
            last.text.push(ch);
            return;
        }
    }
    spans.push(Span { text: ch.to_string(), size, bold, mono, math });
}

pub fn extract_lines(page: &PdfPage, page_index: usize, page_height: f32) -> Result<Vec<Line>, String> {
    let chars = extract_chars(page, page_index, page_height)?;
    Ok(build_lines_from_chars(chars, page_index))
}

pub fn page_size(page: &PdfPage) -> (f32, f32) {
    (page.width().value, page.height().value)
}

pub fn encode_png(img: &DynamicImage) -> Result<Vec<u8>, String> {
    let mut bytes: Vec<u8> = Vec::new();
    let mut cursor = Cursor::new(&mut bytes);
    img.write_to(&mut cursor, ImageFormat::Png).map_err(|e| format!("PNG encode: {}", e))?;
    Ok(bytes)
}

fn fnv_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

fn media_type_for_ext(ext: &str) -> String {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg".to_string(),
        "png" => "image/png".to_string(),
        "gif" => "image/gif".to_string(),
        "webp" => "image/webp".to_string(),
        "svg" => "image/svg+xml".to_string(),
        other => format!("application/octet-stream"),
    }
}

impl ImageRegistry {
    pub fn _dummy(&self) {}
}

pub fn register_bytes(
    registry: &mut ImageRegistry,
    data: Vec<u8>,
    ext: &str,
    page_index: usize,
    xref_tag: &str,
    is_cover: bool,
    base: Option<&str>,
) -> String {
    if data.is_empty() {
        return String::new();
    }
    let sha = fnv_hex(&data);
    if let Some(existing) = registry.by_hash.get(&sha) {
        if is_cover && registry.cover_filename.is_none() {
            registry.cover_filename = Some(existing.clone());
        }
        return existing.clone();
    }
    let mut ext = ext.to_ascii_lowercase();
    if ext == "jpeg" { ext = "jpg".to_string(); }
    let base_name = if let Some(b) = base {
        b.to_string()
    } else if is_cover {
        "cover".to_string()
    } else {
        format!("p{:03}-{}", page_index + 1, xref_tag)
    };
    let used: Vec<String> = registry.entries.iter().map(|e| e.filename.clone()).collect();
    let mut filename = format!("{}.{}", base_name, ext);
    let mut n = 2;
    while used.iter().any(|u| u == &filename) {
        filename = format!("{}-{}.{}", base_name, n, ext);
        n += 1;
    }
    registry.entries.push(ImageEntry {
        filename: filename.clone(),
        data,
        ext: ext.clone(),
        media_type: media_type_for_ext(&ext),
        sha: sha.clone(),
    });
    registry.by_hash.insert(sha, filename.clone());
    if is_cover && registry.cover_filename.is_none() {
        registry.cover_filename = Some(filename.clone());
    }
    filename
}

pub struct ScannedObjects {
    pub images: Vec<ImageRef>,
    pub paths: Vec<PathInfo>,
}

pub fn extract_objects(
    doc: &PdfDocument,
    page: &PdfPage,
    page_index: usize,
    page_height: f32,
    registry: &mut ImageRegistry,
    warnings: &mut Vec<String>,
) -> ScannedObjects {
    let mut images: Vec<ImageRef> = Vec::new();
    let mut paths: Vec<PathInfo> = Vec::new();
    let mut img_idx = 0usize;
    for obj in page.objects().iter() {
        match obj.object_type() {
            PdfPageObjectType::Image => {
                let quad = match obj.bounds() {
                    Ok(q) => q,
                    Err(_) => continue,
                };
                let (left, right) = (quad.left().value, quad.right().value);
                let (bottom, top) = (quad.bottom().value, quad.top().value);
                let bbox = (left, page_height - top, right, page_height - bottom);
                let img_obj = match obj.as_image_object() {
                    Some(i) => i,
                    None => continue,
                };
                let dynimg = match img_obj.get_processed_image(doc) {
                    Ok(i) => i,
                    Err(_) => match img_obj.get_raw_image() {
                        Ok(i) => i,
                        Err(e) => {
                            warnings.push(format!("page {}: could not extract image: {:?}", page_index + 1, e));
                            continue;
                        }
                    },
                };
                let png = match encode_png(&dynimg) {
                    Ok(b) => b,
                    Err(e) => { warnings.push(format!("page {}: {}", page_index + 1, e)); continue; }
                };
                let is_cover = page_index == 0 && images.is_empty();
                let tag = format!("img{}", img_idx);
                let filename = register_bytes(
                    registry, png, "png", page_index, &tag, is_cover, None
                );
                img_idx += 1;
                if !filename.is_empty() {
                    registry.placements += 1;
                    images.push(ImageRef {
                        filename,
                        page: page_index,
                        bbox,
                        alt: String::new(),
                        caption: String::new(),
                        is_vector: false,
                        is_formula: false,
                    });
                }
            }
            PdfPageObjectType::Path => {
                if let Ok(q) = obj.bounds() {
                    let left = q.left().value;
                    let right = q.right().value;
                    let bottom = q.bottom().value;
                    let top = q.top().value;
                    let bbox = Bbox {
                        x0: left,
                        y0: page_height - top,
                        x1: right,
                        y1: page_height - bottom,
                    };
                    paths.push(PathInfo { bbox });
                }
            }
            _ => {}
        }
    }
    images.sort_by(|a, b| a.bbox.1.partial_cmp(&b.bbox.1).unwrap_or(std::cmp::Ordering::Equal)
        .then(a.bbox.0.partial_cmp(&b.bbox.0).unwrap_or(std::cmp::Ordering::Equal)));
    ScannedObjects { images, paths }
}

pub fn extract_page_data(
    doc: &PdfDocument,
    page_index: usize,
    registry: &mut ImageRegistry,
    warnings: &mut Vec<String>,
    options: &Options,
) -> Result<PageData, String> {
    let page = doc.pages().get(page_index as i32).map_err(|e| format!("page {}: {:?}", page_index + 1, e))?;
    let (width, height) = page_size(&page);
    let lines = extract_lines(&page, page_index, height)?;
    let objs = extract_objects(doc, &page, page_index, height, registry, warnings);
    Ok(PageData {
        index: page_index,
        width,
        height,
        lines,
        images: objs.images,
        tables: Vec::new(),
        paths: objs.paths.into_iter().map(|p| p.bbox).collect(),
        gutters: Vec::new(),
        spanning_ys: Vec::new(),
        col_margins: Vec::new(),
        num_cols: 1,
        median_advance: 0.0,
        ai_items: Vec::new(),
    })
}

pub fn render_page_png(doc: &PdfDocument, page_index: usize, dpi: f32) -> Result<Vec<u8>, String> {
    let page = doc.pages().get(page_index as i32).map_err(|e| format!("page {}: {:?}", page_index + 1, e))?;
    let scale = (dpi / 72.0).max(0.2);
    let config = PdfRenderConfig::new().scale_page_by_factor(scale);
    let bitmap = page.render_with_config(&config).map_err(|e| format!("render page {}: {:?}", page_index + 1, e))?;
    let img = bitmap.as_image().map_err(|e| format!("render image page {}: {:?}", page_index + 1, e))?;
    encode_png(&img)
}

pub fn render_crop_png(doc: &PdfDocument, page_index: usize, bbox: &Bbox, dpi: f32) -> Result<Vec<u8>, String> {
    let page = doc.pages().get(page_index as i32).map_err(|e| format!("page {}: {:?}", page_index + 1, e))?;
    let (pw, ph) = page_size(&page);
    let scale = (dpi / 72.0).max(0.2);
    let config = PdfRenderConfig::new().scale_page_by_factor(scale);
    let bitmap = page.render_with_config(&config).map_err(|e| format!("render page {}: {:?}", page_index + 1, e))?;
    let img = bitmap.as_image().map_err(|e| format!("render image page {}: {:?}", page_index + 1, e))?;
    let px0 = ((bbox.x0.max(0.0) * scale).floor() as u32).min(img.width().saturating_sub(1));
    let py0 = ((bbox.y0.max(0.0) * scale).floor() as u32).min(img.height().saturating_sub(1));
    let px1 = ((bbox.x1.min(pw) * scale).ceil() as u32).min(img.width());
    let py1 = ((bbox.y1.min(ph) * scale).ceil() as u32).min(img.height());
    if px1 <= px0 || py1 <= py0 {
        return encode_png(&img);
    }
    let cropped = image::imageops::crop_imm(&img, px0, py0, px1 - px0, py1 - py0).to_image();
    encode_png(&DynamicImage::ImageRgba8(cropped))
}

/// Extract a single page to a temporary PDF (for an external AI/OCR command).
pub fn extract_single_page_pdf(pdfium: &Pdfium, doc: &PdfDocument, page_index: usize, path: &Path) -> Result<(), String> {
    let mut new_doc = pdfium.create_new_pdf().map_err(|e| format!("create temp pdf: {:?}", e))?;
    new_doc
        .pages_mut()
        .copy_page_from_document(doc, page_index as i32, 0)
        .map_err(|e| format!("copy page to temp pdf: {:?}", e))?;
    new_doc.save_to_file(path).map_err(|e| format!("save temp pdf: {:?}", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_missing_pdfium_path_is_an_error() {
        let err = locate_pdfium_lib(Some("/definitely/missing/libpdfium.so"))
            .expect_err("explicit missing path must error");
        assert!(err.contains("/definitely/missing/libpdfium.so"), "err={}", err);
        assert!(err.contains("--pdfium-lib"), "err={}", err);
    }

    fn scratch_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "pdf2epub-rs-pdfium-{}-{}-{}",
            label,
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    #[test]
    fn platform_library_names_match_os() {
        assert_eq!(pdfium_lib_names_for_os("linux"), &["libpdfium.so"]);
        assert_eq!(pdfium_lib_names_for_os("macos"), &["libpdfium.dylib"]);
        assert_eq!(pdfium_lib_names_for_os("darwin"), &["libpdfium.dylib"]);
        assert_eq!(pdfium_lib_names_for_os("windows"), &["pdfium.dll"]);
        let host = platform_pdfium_lib_names();
        assert_eq!(host.len(), 1);
        if cfg!(target_os = "windows") {
            assert_eq!(host[0], "pdfium.dll");
        } else if cfg!(target_os = "macos") {
            assert_eq!(host[0], "libpdfium.dylib");
        } else {
            assert_eq!(host[0], "libpdfium.so");
        }
    }

    #[test]
    fn platform_lib_candidates_resolve_in_existing_locations() {
        let root = scratch_dir("candidates");
        for os in ["linux", "macos", "windows"] {
            let names = pdfium_lib_names_for_os(os);
            let name = names[0];
            let base = root.join(os);
            let manifest = base.join("checkout");
            let exe_dir = base.join("package");
            let vendor_lib_dir = manifest.join("vendor/pdfium/lib");
            std::fs::create_dir_all(&vendor_lib_dir).unwrap();
            std::fs::create_dir_all(&exe_dir).unwrap();

            let candidates = pdfium_lib_candidates(names, None, Some(&exe_dir), Some(&manifest));
            assert_eq!(candidates[0], PathBuf::from("vendor/pdfium/lib").join(name));
            assert_eq!(candidates[1], PathBuf::from("vendor/pdfium").join(name));
            assert_eq!(candidates[2], PathBuf::from(name));
            assert!(candidates.contains(&exe_dir.join(name)));
            assert!(candidates.contains(&manifest.join("vendor/pdfium/lib").join(name)));
            assert!(candidates.contains(&manifest.join("vendor/pdfium").join(name)));
            let absolute: Vec<PathBuf> = candidates
                .iter()
                .filter(|p| p.is_absolute())
                .cloned()
                .collect();

            // PDFIUM_PATH is checked first.
            let env_lib = base.join("env").join(name);
            std::fs::create_dir_all(env_lib.parent().unwrap()).unwrap();
            std::fs::write(&env_lib, b"fake").unwrap();
            let candidates = pdfium_lib_candidates(names, Some(&env_lib), Some(&exe_dir), Some(&manifest));
            assert_eq!(candidates[0], env_lib);
            assert_eq!(first_existing_file(&candidates).as_deref(), Some(env_lib.as_path()));
            std::fs::remove_file(&env_lib).unwrap();

            // The vendored library under the project root is found.
            let vendored = vendor_lib_dir.join(name);
            std::fs::write(&vendored, b"fake").unwrap();
            assert_eq!(first_existing_file(&absolute).as_deref(), Some(vendored.as_path()));
            std::fs::remove_file(&vendored).unwrap();

            // A bundled library beside the executable is found next.
            let beside_exe = exe_dir.join(name);
            std::fs::write(&beside_exe, b"fake").unwrap();
            assert_eq!(first_existing_file(&absolute).as_deref(), Some(beside_exe.as_path()));
            std::fs::remove_file(&beside_exe).unwrap();

            // Missing absolute candidates resolve to None.
            assert!(first_existing_file(&absolute).is_none());
        }
        std::fs::remove_dir_all(&root).expect("remove scratch dir");
    }

    #[test]
    fn font_name_classification_helpers() {
        assert!(is_bold_font("Helvetica-Bold", None));
        assert!(is_bold_font("TimesNewRomanPS-BoldMT", None));
        assert!(!is_bold_font("Helvetica", None));
        assert!(is_mono_font("Courier", false));
        assert!(is_mono_font("DejaVuSansMono", false));
        assert!(!is_mono_font("Helvetica", false));
        assert!(is_math_font("Symbol"));
        assert!(is_math_font("CMSY10"));
        assert!(!is_math_font("Helvetica"));
    }
}
