// Optional AI / OCR fallback for pages with no or thin text layer.
// Fully isolated: the deterministic core path never touches this module's
// heavy backends unless --ai-command/--ai-backend (or --ai-fallback always)
// invokes them.

use crate::model::*;
use crate::pdf;
use crate::text::{collapse_ws, normalize_text};
use pdfium_render::prelude::*;
use regex::Regex;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

static MD_IMAGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"!\[([^\]]*)\]\(([^) ]+)(?:\s+"[^"]*")?\)"#).unwrap());
static MD_HEADING_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(#{1,6})\s+(.*)$").unwrap());

fn resolve_command(opts: &Options) -> Option<String> {
    if let Some(cmd) = &opts.ai_command {
        if !cmd.trim().is_empty() {
            return Some(cmd.clone());
        }
    }
    match opts.ai_backend.as_deref() {
        Some("tesseract") => Some("tesseract {image} stdout".to_string()),
        Some("marker") => {
            let python = std::env::var("PDF2EPUB_PYTHON").unwrap_or_else(|_| "python3".to_string());
            let repo = std::env::var("PDF2EPUB_REPO_ROOT").unwrap_or_else(|_| ".".to_string());
            let cmd = format!(
                "\"{}\" \"{}/main.py\" \"{{pdf}}\" \"{{outdir}}\" --skip-epub",
                python, repo
            );
            Some(cmd)
        }
        _ => None,
    }
}

fn split_runs_plain(text: &str) -> Vec<(String, bool)> {
    // Preserve basic **bold** markers from AI markdown.
    let mut runs: Vec<(String, bool)> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("**") {
        let after = &rest[start + 2..];
        if let Some(end) = after.find("**") {
            let before = &rest[..start];
            if !before.is_empty() {
                runs.push((before.to_string(), false));
            }
            let bold = &after[..end];
            if !bold.is_empty() {
                runs.push((bold.to_string(), true));
            }
            rest = &after[end + 2..];
        } else {
            break;
        }
    }
    if !rest.is_empty() {
        runs.push((rest.to_string(), false));
    }
    if runs.is_empty() {
        runs.push((text.to_string(), false));
    }
    runs
}

fn markdown_to_items(
    text: &str,
    base_dir: &Path,
    page_idx: usize,
    registry: &mut ImageRegistry,
    warnings: &mut Vec<String>,
) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    // Normalize each line individually: normalize_text() turns newlines into
    // spaces, which would collapse the whole markdown document into one line.
    let raw = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut para_lines: Vec<String> = Vec::new();
    let mut in_code = false;
    let mut code_lines: Vec<String> = Vec::new();
    let flush_para = |para_lines: &mut Vec<String>, items: &mut Vec<Item>| {
        if para_lines.is_empty() { return; }
        let joined = para_lines.join(" ");
        let cleaned = collapse_ws(&joined);
        if !cleaned.is_empty() {
            let runs = split_runs_plain(&cleaned);
            items.push(Item::Paragraph { runs });
        }
        para_lines.clear();
    };
    for raw_line in raw.split('\n') {
        let normalized_line = normalize_text(raw_line);
        let line = normalized_line.trim_end();
        if line.trim_start().starts_with("```") {
            flush_para(&mut para_lines, &mut items);
            if in_code {
                items.push(Item::Code { text: code_lines.join("\n") });
                code_lines.clear();
                in_code = false;
            } else {
                in_code = true;
            }
            continue;
        }
        if in_code {
            code_lines.push(line.to_string());
            continue;
        }
        if line.trim().is_empty() {
            flush_para(&mut para_lines, &mut items);
            continue;
        }
        if let Some(cap) = MD_HEADING_RE.captures(line.trim()) {
            flush_para(&mut para_lines, &mut items);
            let level = cap.get(1).map(|m| m.as_str().len()).unwrap_or(1).clamp(1, 6) as u8;
            let text = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim().to_string();
            if !text.is_empty() {
                items.push(Item::Heading { level, text });
            }
            continue;
        }
        if line.trim_start().starts_with("> ") {
            flush_para(&mut para_lines, &mut items);
            let stripped = line.trim_start().trim_start_matches("> ");
            let runs = split_runs_plain(&collapse_ws(stripped));
            // Merge consecutive blockquote lines.
            if let Some(Item::Blockquote { lines }) = items.last_mut() {
                lines.push(runs);
            } else {
                items.push(Item::Blockquote { lines: vec![runs] });
            }
            continue;
        }
        if let Some(cap) = MD_IMAGE_RE.captures(line) {
            flush_para(&mut para_lines, &mut items);
            let alt = cap.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
            let src = cap.get(2).map(|m| m.as_str()).unwrap_or("");
            let local = base_dir.join(src);
            if local.is_file() {
                if let Ok(data) = fs::read(&local) {
                    let ext = local.extension().and_then(|e| e.to_str()).unwrap_or("png").to_ascii_lowercase();
                    let media_ext = if ext == "jpeg" { "jpg".to_string() } else { ext.clone() };
                    let base = format!("p{:03}-ai-img", page_idx + 1);
                    let filename = pdf::register_bytes(registry, data, &media_ext, page_idx, "ai", false, Some(&base));
                    if !filename.is_empty() {
                        registry.placements += 1;
                        items.push(Item::Image { filename, caption: alt.clone(), alt });
                    }
                }
            } else {
                warnings.push(format!("page {}: AI image not found: {}", page_idx + 1, src));
            }
            continue;
        }
        // Markdown table line: collect as plain paragraph if not handled.
        para_lines.push(line.trim().to_string());
    }
    flush_para(&mut para_lines, &mut items);
    if in_code && !code_lines.is_empty() {
        items.push(Item::Code { text: code_lines.join("\n") });
    }
    items
}

fn find_md_file(dir: &Path) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let entries = match fs::read_dir(&d) { Ok(e) => e, Err(_) => continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()) == Some("md") {
                return Some(p);
            }
        }
    }
    None
}

pub fn run_ai_fallback(
    pdfium: &Pdfium,
    doc: &PdfDocument,
    page_index: usize,
    registry: &mut ImageRegistry,
    warnings: &mut Vec<String>,
    opts: &Options,
) -> Option<Vec<Item>> {
    let template = resolve_command(opts)?;
    let tmp_dir = std::env::temp_dir().join(format!("pdf2epub-rs-ai-{}-{}", std::process::id(), page_index + 1));
    if let Err(e) = fs::create_dir_all(&tmp_dir) {
        warnings.push(format!("page {}: AI temp dir failed: {}", page_index + 1, e));
        return None;
    }
    let pdf_path = tmp_dir.join(format!("page-{:04}.pdf", page_index + 1));
    if let Err(e) = pdf::extract_single_page_pdf(pdfium, doc, page_index, &pdf_path) {
        warnings.push(format!("page {}: AI single-page PDF failed: {}", page_index + 1, e));
        let _ = fs::remove_dir_all(&tmp_dir);
        return None;
    }
    let out_md = tmp_dir.join("ai-out.md");
    let out_dir = tmp_dir.join("out");
    let _ = fs::create_dir_all(&out_dir);
    let image_path = tmp_dir.join("page.png");
    let needs_image = template.contains("{image}");
    if needs_image {
        if let Ok(png) = pdf::render_page_png(doc, page_index, opts.fallback_dpi) {
            let _ = fs::write(&image_path, png);
        }
    }
    let cmd = template
        .replace("{pdf}", &pdf_path.to_string_lossy())
        .replace("{out}", &out_md.to_string_lossy())
        .replace("{outdir}", &out_dir.to_string_lossy())
        .replace("{dir}", &tmp_dir.to_string_lossy())
        .replace("{image}", &image_path.to_string_lossy())
        .replace("{page}", &(page_index + 1).to_string());
    let mut command = Command::new("sh");
    command.arg("-c").arg(&cmd).current_dir(&tmp_dir);
    let output = match command.output() {
        Ok(o) => o,
        Err(e) => {
            warnings.push(format!("page {}: AI command failed to start: {}", page_index + 1, e));
            let _ = fs::remove_dir_all(&tmp_dir);
            return None;
        }
    };
    let mut text = String::new();
    if out_md.is_file() {
        text = fs::read_to_string(&out_md).unwrap_or_default();
    }
    if text.trim().is_empty() {
        if let Some(md) = find_md_file(&out_dir) {
            text = fs::read_to_string(&md).unwrap_or_default();
            if let Some(parent) = md.parent() {
                let mut items = markdown_to_items(&text, parent, page_index, registry, warnings);
                if !items.is_empty() {
                    let _ = fs::remove_dir_all(&tmp_dir);
                    return Some(std::mem::take(&mut items));
                }
            }
        }
    }
    if text.trim().is_empty() {
        text = String::from_utf8_lossy(&output.stdout).to_string();
    }
    if text.trim().is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        warnings.push(format!(
            "page {}: AI command produced no output (exit {:?}): {}",
            page_index + 1,
            output.status.code(),
            stderr.chars().take(200).collect::<String>()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        return None;
    }
    let items = markdown_to_items(&text, &tmp_dir, page_index, registry, warnings);
    let _ = fs::remove_dir_all(&tmp_dir);
    if items.is_empty() { None } else { Some(items) }
}

// Keep Write referenced for environments where the normal flush path is optimized out.
#[allow(dead_code)]
fn _touch_write(mut w: impl Write) {
    let _ = w.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::runs_text;

    #[test]
    fn markdown_to_items_preserves_heading_paragraph_blockquote_and_code() {
        let text = "# Recovered Heading\n\nFirst paragraph line one\nline two.\n\n> quoted line\n> second line\n\n```\ncode one\ncode two\n```\n";
        let mut registry = ImageRegistry::default();
        let mut warnings = Vec::new();
        let items = markdown_to_items(text, Path::new("/tmp"), 0, &mut registry, &mut warnings);
        assert!(warnings.is_empty(), "warnings={:?}", warnings);
        assert_eq!(items.len(), 4, "items={:?}", items);
        match &items[0] {
            Item::Heading { level, text } => {
                assert_eq!(*level, 1);
                assert_eq!(text, "Recovered Heading");
            }
            other => panic!("expected heading, got {:?}", other),
        }
        match &items[1] {
            Item::Paragraph { runs } => {
                assert_eq!(runs_text(runs), "First paragraph line one line two.");
            }
            other => panic!("expected paragraph, got {:?}", other),
        }
        match &items[2] {
            Item::Blockquote { lines } => {
                assert_eq!(lines.len(), 2);
                assert_eq!(runs_text(&lines[0]), "quoted line");
            }
            other => panic!("expected blockquote, got {:?}", other),
        }
        match &items[3] {
            Item::Code { text } => assert_eq!(text, "code one\ncode two"),
            other => panic!("expected code, got {:?}", other),
        }
    }

    #[test]
    fn split_runs_plain_preserves_bold_markers() {
        assert_eq!(
            split_runs_plain("plain **bold words** after"),
            vec![
                ("plain ".to_string(), false),
                ("bold words".to_string(), true),
                (" after".to_string(), false),
            ]
        );
        assert_eq!(split_runs_plain("unmatched ** marker"), vec![("unmatched ** marker".to_string(), false)]);
    }
}
