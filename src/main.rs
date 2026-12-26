#!/usr/bin/env rust
// pdf2epub-rs: fast, layout-aware, deterministic PDF -> EPUB 3 / Markdown converter.

mod ai;
mod epub;
mod layout;
mod model;
mod pdf;
mod pdfium_fetch;
mod text;

use model::*;
use pdfium_render::prelude::*;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn usage() -> &'static str {
    "Usage: pdf2epub-rs INPUT.pdf OUTPUT_DIR [options]\n\
\n\
Options:\n\
  --title TEXT              Override book title (default: PDF metadata title)\n\
  --author TEXT             Override author (default: PDF metadata author)\n\
  --language CODE           Language code (default: en)\n\
  --markdown-only           Skip EPUB generation\n\
  --epub-only               Skip Markdown generation\n\
  --keep-contents           Keep outline Contents / Table of Contents sections\n\
  --max-pages N             Maximum number of pages to process\n\
  --start-page N            1-based page number to start from\n\
  --pdfium-lib PATH         Path to PDFium library (libpdfium.so/libpdfium.dylib/pdfium.dll; default: PDFIUM_PATH, beside executable, vendor path, verified cache, or pinned auto-download)\n\
  --no-download             Disable automatic PDFium download fallback (also PDF2EPUB_NO_DOWNLOAD=1)\n\
  --ai-fallback MODE        never | auto | always (default: auto)\n\
  --ai-command CMD          Shell command for thin/textless pages; placeholders {pdf} {out} {outdir} {dir} {image} {page}\n\
  --ai-backend BACKEND      Optional built-in command template: marker | tesseract\n\
  --fallback-dpi N          DPI for rendered fallback/vector figures (default: 150)\n\
  --help                    Show this help\n"
}

fn parse_args() -> Result<Options, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{}", usage());
        std::process::exit(if args.is_empty() { 2 } else { 0 });
    }
    let mut positional: Vec<String> = Vec::new();
    let mut opts = Options {
        input_pdf: PathBuf::new(),
        output_dir: PathBuf::new(),
        title: None,
        author: None,
        language: "en".to_string(),
        markdown_only: false,
        epub_only: false,
        keep_contents: false,
        max_pages: None,
        start_page: None,
        pdfium_lib: None,
        no_download: false,
        ai_fallback: "auto".to_string(),
        ai_command: None,
        ai_backend: None,
        fallback_dpi: 150.0,
    };
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        let mut take_value = |name: &str| -> Result<String, String> {
            if let Some(eq) = arg.find('=') {
                return Ok(arg[eq + 1..].to_string());
            }
            if i + 1 >= args.len() {
                return Err(format!("Missing value for {}", name));
            }
            i += 1;
            Ok(args[i].clone())
        };
        match arg.as_str() {
            "--title" => opts.title = Some(take_value("--title")?),
            "--author" => opts.author = Some(take_value("--author")?),
            "--language" => opts.language = take_value("--language")?,
            "--markdown-only" => opts.markdown_only = true,
            "--epub-only" => opts.epub_only = true,
            "--keep-contents" => opts.keep_contents = true,
            "--max-pages" | "--max-pages=" => {
                let v = take_value("--max-pages")?;
                opts.max_pages = Some(v.parse::<usize>().map_err(|_| format!("Invalid --max-pages: {}", v))?);
            }
            "--start-page" | "--start-page=" => {
                let v = take_value("--start-page")?;
                opts.start_page = Some(v.parse::<usize>().map_err(|_| format!("Invalid --start-page: {}", v))?);
            }
            "--pdfium-lib" => opts.pdfium_lib = Some(take_value("--pdfium-lib")?),
            "--no-download" => opts.no_download = true,
            "--ai-fallback" => {
                let v = take_value("--ai-fallback")?;
                if !["never", "auto", "always"].contains(&v.as_str()) {
                    return Err(format!("Invalid --ai-fallback mode: {}", v));
                }
                opts.ai_fallback = v;
            }
            "--ai-command" => opts.ai_command = Some(take_value("--ai-command")?),
            "--ai-backend" => {
                let v = take_value("--ai-backend")?;
                if !["marker", "tesseract"].contains(&v.as_str()) {
                    return Err(format!("Invalid --ai-backend: {}", v));
                }
                opts.ai_backend = Some(v);
            }
            "--fallback-dpi" => {
                let v = take_value("--fallback-dpi")?;
                opts.fallback_dpi = v.parse::<f32>().map_err(|_| format!("Invalid --fallback-dpi: {}", v))?;
            }
            a if a.starts_with("--title=") => opts.title = Some(take_value("--title")?),
            a if a.starts_with("--author=") => opts.author = Some(take_value("--author")?),
            a if a.starts_with("--language=") => opts.language = take_value("--language")?,
            a if a.starts_with("--pdfium-lib=") => opts.pdfium_lib = Some(take_value("--pdfium-lib")?),
            a if a.starts_with("--ai-command=") => opts.ai_command = Some(take_value("--ai-command")?),
            a if a.starts_with("--ai-backend=") => {
                let v = take_value("--ai-backend")?;
                if !["marker", "tesseract"].contains(&v.as_str()) {
                    return Err(format!("Invalid --ai-backend: {}", v));
                }
                opts.ai_backend = Some(v);
            }
            a if a.starts_with("--fallback-dpi=") => {
                let v = take_value("--fallback-dpi")?;
                opts.fallback_dpi = v.parse::<f32>().map_err(|_| format!("Invalid --fallback-dpi: {}", v))?;
            }
            a if a.starts_with("--ai-fallback=") => {
                let v = take_value("--ai-fallback")?;
                if !["never", "auto", "always"].contains(&v.as_str()) {
                    return Err(format!("Invalid --ai-fallback mode: {}", v));
                }
                opts.ai_fallback = v;
            }
            a if a.starts_with("--max-pages=") => {
                let v = take_value("--max-pages")?;
                opts.max_pages = Some(v.parse::<usize>().map_err(|_| format!("Invalid --max-pages: {}", v))?);
            }
            a if a.starts_with("--start-page=") => {
                let v = take_value("--start-page")?;
                opts.start_page = Some(v.parse::<usize>().map_err(|_| format!("Invalid --start-page: {}", v))?);
            }
            a if a.starts_with('-') => return Err(format!("Unknown option: {}", a)),
            _ => positional.push(arg.clone()),
        }
        i += 1;
    }
    if positional.len() != 2 {
        return Err(format!("Expected INPUT.pdf and OUTPUT_DIR (got {} positional args)", positional.len()));
    }
    opts.input_pdf = PathBuf::from(&positional[0]);
    opts.output_dir = PathBuf::from(&positional[1]);
    if opts.markdown_only && opts.epub_only {
        return Err("--markdown-only and --epub-only cannot be combined".to_string());
    }
    if !opts.input_pdf.is_file() {
        return Err(format!("Input PDF does not exist: {}", opts.input_pdf.display()));
    }
    if opts.input_pdf.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("pdf")) != Some(true) {
        return Err(format!("Input must be a PDF file: {}", opts.input_pdf.display()));
    }
    Ok(opts)
}

fn count_report(sections: &[Section]) -> serde_json::Value {
    let mut paragraphs = 0usize;
    let mut blockquotes = 0usize;
    let mut scene_breaks = 0usize;
    let mut tables = 0usize;
    let mut lists = 0usize;
    let mut code_blocks = 0usize;
    let mut formulas = 0usize;
    let mut image_items = 0usize;
    let mut headings = 0usize;
    let mut text_chars = 0usize;
    for sec in sections {
        headings += 1;
        for item in &sec.items {
            match item {
                Item::Heading { .. } => headings += 1,
                Item::Paragraph { runs } => {
                    paragraphs += 1;
                    text_chars += text::runs_text(runs).chars().count();
                }
                Item::Blockquote { lines } => {
                    blockquotes += 1;
                    for l in lines { text_chars += text::runs_text(l).chars().count(); }
                }
                Item::SceneBreak => scene_breaks += 1,
                Item::Image { .. } => image_items += 1,
                Item::Table { rows, .. } => {
                    tables += 1;
                    for row in rows {
                        for cell in row { text_chars += cell.chars().count(); }
                    }
                }
                Item::List(block) => {
                    fn count_list(block: &ListBlock, lists: &mut usize, text_chars: &mut usize) {
                        *lists += 1;
                        for item in &block.items {
                            *text_chars += text::runs_text(&item.runs).chars().count();
                            for child in &item.children {
                                count_list(child, lists, text_chars);
                            }
                        }
                    }
                    count_list(block, &mut lists, &mut text_chars);
                }
                Item::Code { text } => {
                    code_blocks += 1;
                    text_chars += text.chars().count();
                }
                Item::Formula { text, .. } => {
                    formulas += 1;
                    text_chars += text.chars().count();
                }
                Item::Footnote { lines } => {
                    for l in lines { text_chars += text::runs_text(l).chars().count(); }
                }
            }
        }
    }
    json!({
        "headings": headings,
        "paragraphs": paragraphs,
        "blockquotes": blockquotes,
        "scene_breaks": scene_breaks,
        "tables": tables,
        "lists": lists,
        "code_blocks": code_blocks,
        "formulas": formulas,
        "image_items": image_items,
        "text_chars": text_chars,
    })
}

fn run(opts: &Options) -> Result<serde_json::Value, String> {
    let start = Instant::now();
    let no_download = crate::pdfium_fetch::no_download_requested(opts.no_download);
    let lib_path = pdf::locate_pdfium_lib_with_options(opts.pdfium_lib.as_deref(), no_download)?;
    let bindings = Pdfium::bind_to_library(&lib_path)
        .map_err(|e| format!("Failed to bind libpdfium at {}: {:?}", lib_path.display(), e))?;
    let pdfium = Pdfium::new(bindings);
    let doc = pdfium
        .load_pdf_from_file(&opts.input_pdf, None)
        .map_err(|e| format!("Failed to open PDF {}: {:?}", opts.input_pdf.display(), e))?;

    let info = pdf::doc_info(&doc);
    let input_stem = opts.input_pdf.file_stem().and_then(|s| s.to_str()).unwrap_or("document");
    let title = opts.title.clone().unwrap_or_else(|| {
        if info.title.trim().is_empty() { input_stem.to_string() } else { info.title.trim().to_string() }
    });
    let author = opts.author.clone().unwrap_or_else(|| info.author.trim().to_string());
    let language = if opts.language.trim().is_empty() { "en".to_string() } else { opts.language.trim().to_string() };

    fs::create_dir_all(&opts.output_dir).map_err(|e| format!("create output dir: {}", e))?;
    let images_dir = opts.output_dir.join("images");
    fs::create_dir_all(&images_dir).map_err(|e| format!("create images dir: {}", e))?;
    if let Ok(entries) = fs::read_dir(&images_dir) {
        for e in entries.flatten() {
            if e.path().is_file() {
                let _ = fs::remove_file(e.path());
            }
        }
    }

    let toc = pdf::outline_entries(&doc);
    let mut warnings: Vec<String> = Vec::new();
    let mut build = layout::build_sections(&toc, info.page_count, opts, &title);
    let mut registry = ImageRegistry::default();

    for sec in build.output_sections.iter_mut() {
        let mut pages = layout::scan_section_pages(&pdfium, &doc, sec, &mut registry, &mut warnings, opts)?;
        layout::build_section_content(sec, std::mem::take(&mut pages), &mut warnings, Vec::new());
    }

    // Save extracted images.
    for img in &registry.entries {
        fs::write(images_dir.join(&img.filename), &img.data)
            .map_err(|e| format!("write image {}: {}", img.filename, e))?;
    }

    let (md_path, epub_path) = epub::output_paths(&opts.output_dir, &opts.input_pdf);
    if !opts.epub_only {
        let md = epub::build_markdown(&build.output_sections);
        fs::write(&md_path, md).map_err(|e| format!("write markdown: {}", e))?;
    }
    if !opts.markdown_only {
        epub::write_epub(&epub_path, &info, &title, &author, &language, &build.output_sections, &build.roots, &registry)?;
    }

    let counts = count_report(&build.output_sections);
    let start_page = opts.start_page.unwrap_or(1).max(1);
    let pages_processed = if let Some(max_pages) = opts.max_pages {
        let end = (start_page + max_pages.saturating_sub(1)).min(info.page_count);
        if end >= start_page { end - start_page + 1 } else { 0 }
    } else if start_page <= info.page_count {
        info.page_count - start_page + 1
    } else {
        0
    };
    let skipped_json: Vec<serde_json::Value> = build
        .skipped
        .iter()
        .map(|(title, start, end)| json!({"title": title, "pages": [start, end], "reason": "contents-entry"}))
        .collect();
    let image_files: Vec<String> = registry.entries.iter().map(|e| e.filename.clone()).collect();
    let elapsed = start.elapsed().as_secs_f64();

    let report = json!({
        "input": opts.input_pdf.to_string_lossy(),
        "output_dir": opts.output_dir.to_string_lossy(),
        "title": title,
        "author": author,
        "language": language,
        "pages": pages_processed,
        "total_pdf_pages": info.page_count,
        "sections": build.output_sections.len(),
        "outline_entries": toc.len(),
        "headings": counts["headings"],
        "skipped_sections": skipped_json,
        "images": registry.entries.len(),
        "image_files": image_files,
        "image_placements": registry.placements,
        "cover_image": registry.cover_filename,
        "paragraphs": counts["paragraphs"],
        "blockquotes": counts["blockquotes"],
        "scene_breaks": counts["scene_breaks"],
        "tables": counts["tables"],
        "lists": counts["lists"],
        "code_blocks": counts["code_blocks"],
        "formulas": counts["formulas"],
        "image_items": counts["image_items"],
        "text_chars": counts["text_chars"],
        "epub": if opts.markdown_only { serde_json::Value::Null } else { json!(epub_path.file_name().and_then(|s| s.to_str()).unwrap_or("")) },
        "markdown": if opts.epub_only { serde_json::Value::Null } else { json!(md_path.file_name().and_then(|s| s.to_str()).unwrap_or("")) },
        "pdfium_library": lib_path.to_string_lossy(),
        "ai_fallback": {"mode": opts.ai_fallback, "command": opts.ai_command, "backend": opts.ai_backend},
        "warnings": warnings,
        "duration_seconds": (elapsed * 1000.0).round() / 1000.0,
    });
    let report_path = opts.output_dir.join("conversion-report.json");
    fs::write(&report_path, serde_json::to_string_pretty(&report).map_err(|e| e.to_string())? + "\n")
        .map_err(|e| format!("write report: {}", e))?;
    Ok(report)
}

fn main() {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("Error: {}", e);
            eprintln!("{}", usage());
            std::process::exit(2);
        }
    };
    match run(&opts) {
        Ok(report) => {
            println!(
                "Converted {}: {} pages, {} sections, {} paragraphs, {} images, {} tables, {} scene breaks in {:.2}s",
                opts.input_pdf.file_name().and_then(|s| s.to_str()).unwrap_or("input.pdf"),
                report["pages"], report["sections"], report["paragraphs"],
                report["images"], report["tables"], report["scene_breaks"],
                report["duration_seconds"].as_f64().unwrap_or(0.0)
            );
        }
        Err(e) => {
            eprintln!("Error: {}", e);
            std::process::exit(1);
        }
    }
}
