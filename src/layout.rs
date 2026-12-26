// Layout analysis: headers/footers, tables, vector figures, captions, columns,
// drop caps, epigraphs, lists, code blocks, headings and paragraph reflow.

use crate::model::*;
use crate::pdf;
use crate::text::*;
use pdfium_render::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub struct BuildResult {
    pub output_sections: Vec<Section>,
    pub roots: Vec<Section>,
    pub skipped: Vec<(String, usize, usize)>,
}

pub fn is_contents_title(title: &str) -> bool {
    let key = title.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    key == "contents" || key == "table of contents"
}

pub fn build_sections(
    toc: &[OutlineEntry],
    page_count: usize,
    opts: &Options,
    fallback_title: &str,
) -> BuildResult {
    let start_page = opts.start_page.unwrap_or(1).max(1).min(page_count.max(1));
    let mut end_page = page_count;
    if let Some(max_pages) = opts.max_pages {
        if max_pages == 0 {
            end_page = start_page - 1;
        } else {
            end_page = (start_page + max_pages - 1).min(page_count);
        }
    }
    let mut toc_owned: Vec<OutlineEntry> = toc.to_vec();
    if toc_owned.is_empty() {
        toc_owned.push(OutlineEntry {
            level: 1,
            title: fallback_title.to_string(),
            page: 1,
        });
    }
    let mut all_sections: Vec<Section> = Vec::new();
    let first_outline_page = toc_owned[0].page;
    if start_page == 1 && first_outline_page > 1 {
        let cover_end = first_outline_page.min(end_page + 1);
        if cover_end > 1 {
            let mut s = Section::new("Cover".to_string(), 0, 1, cover_end);
            s.synthetic = true;
            s.raw_start_page = 1;
            s.raw_end_page = cover_end;
            all_sections.push(s);
        }
    }
    for i in 0..toc_owned.len() {
        let e = &toc_owned[i];
        let next_pg = if i + 1 < toc_owned.len() { toc_owned[i + 1].page } else { page_count + 1 };
        let raw_end = e.page.max(next_pg);
        let eff_start = e.page.max(start_page);
        let eff_end = raw_end.min(end_page + 1);
        let mut sec = Section::new(e.title.clone(), e.level.saturating_sub(1), eff_start, eff_end);
        sec.raw_start_page = e.page;
        sec.raw_end_page = raw_end;
        if !opts.keep_contents && is_contents_title(&e.title) {
            sec.skipped = true;
            sec.skip_reason = "contents-entry".to_string();
        }
        sec.empty_range = eff_end <= eff_start;
        all_sections.push(sec);
    }

    let mut filtered: Vec<Section> = Vec::new();
    for sec in all_sections {
        if sec.synthetic {
            if sec.end_page > sec.start_page {
                filtered.push(sec);
            }
            continue;
        }
        if sec.skipped {
            filtered.push(sec);
            continue;
        }
        // Empty entries (commonly an outline item sharing its start page
        // with the next item) still belong in the navigation tree when their
        // page is inside the requested window; they just produce no spine
        // content file.
        let intersects = if sec.empty_range {
            sec.raw_start_page >= start_page && sec.raw_start_page <= end_page
        } else {
            !(sec.raw_end_page <= start_page || sec.raw_start_page > end_page)
        };
        if intersects {
            filtered.push(sec);
        }
    }

    let mut output_sections: Vec<Section> = Vec::new();
    let mut next_counter = 1usize;
    for sec in filtered.iter_mut() {
        if sec.skipped || sec.empty_range {
            continue;
        }
        if sec.synthetic && sec.title == "Cover" {
            sec.filename = "cover.xhtml".to_string();
        } else {
            sec.filename = format!("sec{:03}.xhtml", next_counter);
            next_counter += 1;
        }
        sec.target_filename = sec.filename.clone();
        output_sections.push(sec.clone());
    }
    // Resolve target links for same-page empty entries.
    for idx in 0..filtered.len() {
        if filtered[idx].skipped || !filtered[idx].empty_range {
            continue;
        }
        let mut target = String::new();
        for j in idx + 1..filtered.len() {
            if filtered[j].skipped {
                continue;
            }
            if !filtered[j].empty_range && !filtered[j].filename.is_empty() {
                target = filtered[j].filename.clone();
                break;
            }
        }
        if target.is_empty() {
            let fname = format!("sec{:03}.xhtml", next_counter);
            next_counter += 1;
            filtered[idx].filename = fname.clone();
            filtered[idx].target_filename = fname;
            filtered[idx].empty_range = false;
            output_sections.push(filtered[idx].clone());
        } else {
            filtered[idx].target_filename = target;
        }
    }

    let mut skipped: Vec<(String, usize, usize)> = Vec::new();
    let mut active_entries: Vec<Section> = Vec::new();
    for sec in filtered.iter() {
        if sec.skipped {
            if sec.raw_end_page > sec.raw_start_page {
                skipped.push((sec.title.clone(), sec.raw_start_page, sec.raw_end_page - 1));
            }
            continue;
        }
        active_entries.push(sec.clone());
    }
    fn build_tree(entries: &[Section], idx: &mut usize, parent_depth: Option<usize>) -> Vec<Section> {
        let mut out: Vec<Section> = Vec::new();
        while *idx < entries.len() {
            let e = &entries[*idx];
            if let Some(pd) = parent_depth {
                if e.depth <= pd { break; }
            }
            let depth = e.depth;
            let mut node = entries[*idx].clone();
            *idx += 1;
            node.children = build_tree(entries, idx, Some(depth));
            out.push(node);
        }
        out
    }
    let mut idx = 0usize;
    let roots: Vec<Section> = build_tree(&active_entries, &mut idx, None);
    // Propagate children into output_sections by filename.
    let mut child_map: HashMap<String, Vec<Section>> = HashMap::new();
    fn collect_children(sec: &Section, out: &mut HashMap<String, Vec<Section>>) {
        if !sec.filename.is_empty() {
            out.insert(sec.filename.clone(), sec.children.clone());
        }
        for c in &sec.children {
            collect_children(c, out);
        }
    }
    for r in &roots {
        collect_children(r, &mut child_map);
    }
    for sec in output_sections.iter_mut() {
        if let Some(ch) = child_map.get(&sec.filename) {
            sec.children = ch.clone();
        }
    }
    // Also ensure roots have their children tree intact (recursive clones already).
    BuildResult { output_sections, roots, skipped }
}

// ---------------------------------------------------------------------------
// Running headers and footers
// ---------------------------------------------------------------------------

pub fn remove_running_headers_footers(pages: &mut [PageData]) {
    if pages.is_empty() {
        return;
    }
    let mut repeated: HashMap<String, (HashSet<usize>, usize)> = HashMap::new();
    let mut pagenum_pages: HashSet<usize> = HashSet::new();
    let mut pagenum_lines: Vec<(usize, usize)> = Vec::new();
    let mut band_lines: Vec<(usize, usize, String, bool)> = Vec::new(); // page, line idx, key, is_page_num
    for pd in pages.iter() {
        let h = pd.height;
        let top_limit = h * 0.085;
        let bottom_limit = h * 0.94;
        for (li, line) in pd.lines.iter().enumerate() {
            if line.text.is_empty() { continue; }
            let in_band = line.y1 <= top_limit || line.y0 >= bottom_limit;
            if !in_band { continue; }
            let key = collapse_ws(&line.text).to_lowercase();
            if key.is_empty() || key.chars().count() > 100 { continue; }
            let is_pn = PAGE_NUM_RE.is_match(&key) && key.chars().count() <= 12;
            band_lines.push((pd.index, li, key.clone(), is_pn));
            if is_pn {
                pagenum_pages.insert(pd.index);
                pagenum_lines.push((pd.index, li));
            } else {
                let entry = repeated.entry(key).or_insert_with(|| (HashSet::new(), 0));
                entry.0.insert(pd.index);
                entry.1 += 1;
            }
        }
    }
    let remove_pn = pagenum_pages.len() >= 2;
    let repeated_keys: HashSet<String> = repeated
        .into_iter()
        .filter(|(_, (pgs, _))| pgs.len() >= 2)
        .map(|(k, _)| k)
        .collect();
    if repeated_keys.is_empty() && !remove_pn {
        return;
    }
    for pd in pages.iter_mut() {
        for line in pd.lines.iter_mut() {
            let key = collapse_ws(&line.text).to_lowercase();
            let top_limit = pd.height * 0.085;
            let bottom_limit = pd.height * 0.94;
            let in_band = line.y1 <= top_limit || line.y0 >= bottom_limit;
            if !in_band { continue; }
            if (remove_pn && PAGE_NUM_RE.is_match(&key) && key.chars().count() <= 12)
                || repeated_keys.contains(&key)
            {
                line.flags.header_footer = true;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

fn rows_on_page(pd: &PageData) -> Vec<Vec<usize>> {
    let mut items: Vec<(f32, usize)> = pd
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.text.is_empty() && !l.flags.header_footer && !l.flags.heading_skip)
        .map(|(i, l)| (l.baseline, i))
        .collect();
    items.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut base = 0.0f32;
    let mut cur_size = 12.0f32;
    for (b, idx) in items {
        if cur.is_empty() {
            base = b;
            cur_size = pd.lines[idx].size;
            cur.push(idx);
        } else {
            let tol = (0.25 * cur_size.max(pd.lines[idx].size)).max(2.0);
            if (b - base).abs() <= tol {
                cur.push(idx);
            } else {
                cur.sort_by(|a, b| pd.lines[*a].x0.partial_cmp(&pd.lines[*b].x0).unwrap_or(std::cmp::Ordering::Equal));
                rows.push(std::mem::take(&mut cur));
                base = b;
                cur_size = pd.lines[idx].size;
                cur.push(idx);
            }
        }
    }
    if !cur.is_empty() {
        cur.sort_by(|a, b| pd.lines[*a].x0.partial_cmp(&pd.lines[*b].x0).unwrap_or(std::cmp::Ordering::Equal));
        rows.push(cur);
    }
    rows
}

pub fn detect_tables(pd: &mut PageData) {
    let rows = rows_on_page(pd);
    if rows.len() < 2 { return; }
    let page_area = (pd.width * pd.height).max(1.0);
    let mut i = 0usize;
    let mut found: Vec<TableBlock> = Vec::new();
    while i < rows.len() {
        if rows[i].len() < 2 {
            i += 1;
            continue;
        }
        let start = i;
        let mut j = i + 1;
        let mut prev_y = pd.lines[*rows[i].last().unwrap()].y0;
        while j < rows.len() {
            if rows[j].len() < 2 { break; }
            let y = pd.lines[rows[j][0]].y0;
            if (y - prev_y).max(0.0) > 55.0 && j > start { break; }
            if (y - prev_y).abs() <= 1.0 && j > start + 1 { break; }
            prev_y = y;
            j += 1;
        }
        let run = &rows[start..j];
        if run.len() >= 2 {
            let max_cols = run.iter().map(|r| r.len()).max().unwrap_or(0);
            let total_segs: usize = run.iter().map(|r| r.len()).sum();
            let total_chars: usize = run.iter().flat_map(|r| r.iter()).map(|idx| pd.lines[*idx].text.chars().count()).sum();
            let avg_chars = total_chars as f32 / total_segs.max(1) as f32;
            let mut bbox = Bbox { x0: f32::INFINITY, y0: f32::INFINITY, x1: f32::NEG_INFINITY, y1: f32::NEG_INFINITY };
            for row in run {
                for idx in row {
                    let l = &pd.lines[*idx];
                    bbox.x0 = bbox.x0.min(l.x0);
                    bbox.y0 = bbox.y0.min(l.y0);
                    bbox.x1 = bbox.x1.max(l.x1);
                    bbox.y1 = bbox.y1.max(l.y1);
                }
            }
            // Any thin drawing path (rules/grid) near the table?
            let is_rule = |p: &Bbox| -> bool {
                (p.width() > 25.0 && p.height() < 5.0)
                    || (p.height() > 20.0 && p.width() < 5.0)
            };
            let has_grid = pd.paths.iter().any(|p| {
                let touches = p.x0 < bbox.x1 + 10.0 && p.x1 > bbox.x0 - 10.0 && p.y0 < bbox.y1 + 12.0 && p.y1 > bbox.y0 - 12.0;
                if !touches { return false; }
                is_rule(p)
            });
            // Ruled tables often draw grid lines wider/taller than the text
            // cells.  Include connected rules in the table bbox so they are not
            // later mistaken for a separate vector figure and captions attach
            // to the table.
            if has_grid {
                loop {
                    let before = (bbox.x0, bbox.y0, bbox.x1, bbox.y1);
                    for p in &pd.paths {
                        if is_rule(p) && p.overlaps(&bbox, 20.0) {
                            bbox = bbox.union(p);
                        }
                    }
                    if (bbox.x0, bbox.y0, bbox.x1, bbox.y1) == before {
                        break;
                    }
                }
            }
            // Without ruling lines, prose laid out in columns can look like a
            // borderless table (same baselines, repeated x positions).  Require
            // tabular signals: a grid, or a strong header plus short cells, or
            // short data-like cells without sentence punctuation.  Multi-column
            // body text typically has several words per line and/or sentence
            // punctuation, so it is rejected here and handled by column
            // reading-order detection instead.
            let total_words: usize = run
                .iter()
                .flat_map(|r| r.iter())
                .map(|idx| pd.lines[*idx].text.split_whitespace().count())
                .sum();
            let avg_words = total_words as f32 / total_segs.max(1) as f32;
            let sentence_cells: usize = run
                .iter()
                .flat_map(|r| r.iter())
                .filter(|idx| {
                    let t = pd.lines[**idx].text.trim_end();
                    t.ends_with('.') || t.ends_with('!') || t.ends_with('?')
                })
                .count();
            let sentence_ratio = sentence_cells as f32 / total_segs.max(1) as f32;
            let prose_like = avg_words >= 2.5 || sentence_ratio > 0.25;
            let first_row_all = &run[0];
            let first_row_bold = !first_row_all.is_empty()
                && first_row_all.iter().all(|idx| pd.lines[*idx].bold_start);
            let header_letters: Vec<char> = first_row_all
                .iter()
                .flat_map(|idx| pd.lines[*idx].text.chars())
                .filter(|c| c.is_alphabetic())
                .collect();
            let first_row_upper = !header_letters.is_empty()
                && header_letters.iter().all(|c| c.is_uppercase());
            let header_strong = first_row_bold || first_row_upper;
            let accept = has_grid
                || (!prose_like
                    && ((header_strong && max_cols >= 2 && avg_chars < 45.0 && avg_words <= 3.0)
                        || (max_cols >= 2
                            && avg_chars < 24.0
                            && avg_words <= 2.0
                            && run.len() >= 2)));
            if accept && bbox.area() < 0.85 * page_area {
                // Build column clusters from x0 values.
                let mut col_xs: Vec<f32> = run.iter().flat_map(|r| r.iter()).map(|idx| pd.lines[*idx].x0).collect();
                col_xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let mut col_clusters: Vec<(f32, usize)> = Vec::new();
                for x in col_xs {
                    if let Some(last) = col_clusters.last_mut() {
                        if (x - last.0).abs() <= 18.0 {
                            let n = last.1 as f32;
                            last.0 = (last.0 * n + x) / (n + 1.0);
                            last.1 += 1;
                            continue;
                        }
                    }
                    col_clusters.push((x, 1));
                }
                let num_cols = col_clusters.len();
                if num_cols >= 2 {
                    let mut table_rows: Vec<Vec<String>> = Vec::new();
                    let mut used_indices: Vec<usize> = Vec::new();
                    let mut header_bold = false;
                    for (ri, row) in run.iter().enumerate() {
                        let mut cells = vec![String::new(); num_cols];
                        for idx in row {
                            let l = &pd.lines[*idx];
                            let mut best = 0usize;
                            let mut best_d = f32::INFINITY;
                            for (ci, (cx, _)) in col_clusters.iter().enumerate() {
                                let d = (l.x0 - *cx).abs();
                                if d < best_d { best_d = d; best = ci; }
                            }
                            if cells[best].is_empty() {
                                cells[best] = l.text.clone();
                            } else {
                                cells[best].push(' ');
                                cells[best].push_str(&l.text);
                            }
                            if ri == 0 && l.bold_start { header_bold = true; }
                            used_indices.push(*idx);
                        }
                        table_rows.push(cells);
                    }
                    let nonempty_total: usize = table_rows.iter().map(|r| r.iter().filter(|c| !c.is_empty()).count()).sum();
                    let fill_ratio = nonempty_total as f32 / (table_rows.len() * num_cols).max(1) as f32;
                    let rows_ge2 = table_rows.iter().filter(|r| r.iter().filter(|c| !c.is_empty()).count() >= 2).count();
                    let cols_used = (0..num_cols).filter(|ci| table_rows.iter().filter(|r| !r[*ci].is_empty()).count() >= 2).count();
                    let looks_like_table = rows_ge2 >= 2
                        && rows_ge2 * 2 >= table_rows.len()
                        && cols_used >= 2
                        && (fill_ratio >= 0.45 || has_grid);
                    if !looks_like_table {
                        i = j.max(start + 1);
                        continue;
                    }
                    let first_text = &table_rows[0];
                    let all_upper = first_text.iter().filter(|s| !s.is_empty()).all(|s| {
                        let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).collect();
                        !letters.is_empty() && letters.iter().all(|c| c.is_uppercase())
                    });
                    let has_header = header_bold || all_upper || has_grid;
                    for idx in used_indices {
                        pd.lines[idx].flags.table_cell = true;
                    }
                    found.push(TableBlock {
                        page: pd.index,
                        bbox,
                        rows: table_rows,
                        has_header,
                        caption: String::new(),
                    });
                }
            }
        }
        i = j.max(start + 1);
    }
    if !found.is_empty() {
        pd.tables.extend(found);
    }
}

// ---------------------------------------------------------------------------
// Vector figures, fallback rendering, formula regions
// ---------------------------------------------------------------------------

fn text_chars_excluding_headers(pd: &PageData) -> usize {
    pd.lines
        .iter()
        .filter(|l| !l.flags.header_footer)
        .map(|l| l.text.chars().filter(|c| !c.is_whitespace()).count())
        .sum()
}

fn clusters_from_paths(paths: &[Bbox]) -> Vec<Bbox> {
    let mut clusters: Vec<Bbox> = Vec::new();
    for p in paths {
        if p.width() <= 0.8 && p.height() <= 0.8 { continue; }
        let mut merged = Bbox { x0: p.x0, y0: p.y0, x1: p.x1, y1: p.y1 };
        let mut keep: Vec<Bbox> = Vec::new();
        for c in clusters.into_iter() {
            if merged.overlaps(&c, 18.0) {
                merged = merged.union(&c);
            } else {
                keep.push(c);
            }
        }
        // Repeat merge in case unions now touch previous clusters.
        let mut changed = true;
        while changed {
            changed = false;
            let mut next_keep: Vec<Bbox> = Vec::new();
            for c in keep.into_iter() {
                if merged.overlaps(&c, 18.0) {
                    merged = merged.union(&c);
                    changed = true;
                } else {
                    next_keep.push(c);
                }
            }
            keep = next_keep;
        }
        keep.push(merged);
        clusters = keep;
    }
    clusters
}

pub fn detect_vector_figures_and_formulas(
    doc: &PdfDocument,
    pd: &mut PageData,
    registry: &mut ImageRegistry,
    warnings: &mut Vec<String>,
    opts: &Options,
) {
    let page_area = (pd.width * pd.height).max(1.0);
    let text_chars = text_chars_excluding_headers(pd);
    let has_text = text_chars > 0;
    let has_images = !pd.images.is_empty();

    // Textless page with no raster image: render the whole page deterministically
    // as a full-page image (fallback path; covers vector-only/scanned-like pages).
    if !has_text && !has_images {
        match pdf::render_page_png(doc, pd.index, opts.fallback_dpi) {
            Ok(png) => {
                let base = format!("p{:03}-page", pd.index + 1);
                let is_cover = pd.index == 0;
                let filename = pdf::register_bytes(registry, png, "png", pd.index, "page", is_cover, Some(&base));
                if !filename.is_empty() {
                    registry.placements += 1;
                    pd.images.push(ImageRef {
                        filename,
                        page: pd.index,
                        bbox: (0.0, 0.0, pd.width, pd.height),
                        alt: String::new(),
                        caption: String::new(),
                        is_vector: true,
                        is_formula: false,
                    });
                }
            }
            Err(e) => warnings.push(format!("page {}: fallback render failed: {}", pd.index + 1, e)),
        }
        return;
    }
    // Textless page with a raster image is already an image page; done.
    if !has_text {
        return;
    }

    // Filter valid vector paths (ignore page-sized backgrounds and table grids).
    let table_boxes: Vec<Bbox> = pd.tables.iter().map(|t| t.bbox.clone()).collect();
    let valid_paths: Vec<Bbox> = pd
        .paths
        .iter()
        .filter(|p| {
            if p.width() <= 1.0 && p.height() <= 1.0 { return false; }
            if p.x0 < -20.0 || p.y0 < -20.0 || p.x1 > pd.width + 20.0 || p.y1 > pd.height + 20.0 {
                return false;
            }
            if p.area() > 0.55 * page_area { return false; }
            if table_boxes.iter().any(|tb| p.overlaps(tb, 4.0)) { return false; }
            true
        })
        .cloned()
        .collect();
    let clusters = clusters_from_paths(&valid_paths);
    let mut vec_idx = 0usize;
    for cluster in clusters {
        let w = cluster.width();
        let h = cluster.height();
        if w < 24.0 || h < 24.0 { continue; }
        if w / h.max(1.0) > 40.0 || h / w.max(1.0) > 40.0 { continue; }
        // Ignore clusters that are basically full-page frames or that enclose
        // most of the page's text lines (background panels).
        if w > 0.92 * pd.width && h > 0.92 * pd.height { continue; }
        let active_lines: Vec<&Line> = pd.lines.iter().filter(|l| !l.text.is_empty() && !l.flags.header_footer && !l.flags.table_cell).collect();
        if !active_lines.is_empty() {
            let inside = active_lines.iter().filter(|l| {
                let cx = (l.x0 + l.x1) * 0.5;
                let cy = (l.y0 + l.y1) * 0.5;
                cx >= cluster.x0 && cx <= cluster.x1 && cy >= cluster.y0 && cy <= cluster.y1
            }).count();
            if inside * 2 >= active_lines.len() { continue; }
        }
        match pdf::render_crop_png(doc, pd.index, &cluster, opts.fallback_dpi) {
            Ok(png) => {
                let base = format!("p{:03}-vec{}", pd.index + 1, vec_idx);
                vec_idx += 1;
                let filename = pdf::register_bytes(registry, png, "png", pd.index, "vec", false, Some(&base));
                if !filename.is_empty() {
                    registry.placements += 1;
                    pd.images.push(ImageRef {
                        filename,
                        page: pd.index,
                        bbox: (cluster.x0, cluster.y0, cluster.x1, cluster.y1),
                        alt: String::new(),
                        caption: String::new(),
                        is_vector: true,
                        is_formula: false,
                    });
                    // Text labels inside the vector region are now rendered in
                    // the image; avoid duplicating them as body text.
                    for line in pd.lines.iter_mut() {
                        if line.flags.table_cell || line.flags.header_footer { continue; }
                        let cx = (line.x0 + line.x1) * 0.5;
                        let cy = (line.y0 + line.y1) * 0.5;
                        if cx >= cluster.x0 && cx <= cluster.x1 && cy >= cluster.y0 && cy <= cluster.y1 {
                            line.flags.heading_skip = true;
                        }
                    }
                }
            }
            Err(e) => warnings.push(format!("page {}: vector figure render failed: {}", pd.index + 1, e)),
        }
    }

    // Display formula regions: consecutive lines flagged as math.
    let mut math_indices: Vec<usize> = pd
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.math && !l.flags.header_footer && !l.flags.table_cell && !l.flags.heading_skip)
        .map(|(i, _)| i)
        .collect();
    if !math_indices.is_empty() {
        math_indices.sort_by(|a, b| pd.lines[*a].y0.partial_cmp(&pd.lines[*b].y0).unwrap_or(std::cmp::Ordering::Equal));
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for idx in math_indices {
            if let Some(last_group) = groups.last_mut() {
                let last = *last_group.last().unwrap();
                if (pd.lines[idx].y0 - pd.lines[last].y0) <= pd.lines[last].size * 2.4 {
                    last_group.push(idx);
                    continue;
                }
            }
            groups.push(vec![idx]);
        }
        let mut f_idx = 0usize;
        for group in groups {
            let mut bbox = Bbox { x0: f32::INFINITY, y0: f32::INFINITY, x1: f32::NEG_INFINITY, y1: f32::NEG_INFINITY };
            let mut texts: Vec<String> = Vec::new();
            for idx in &group {
                let l = &pd.lines[*idx];
                bbox.x0 = bbox.x0.min(l.x0);
                bbox.y0 = bbox.y0.min(l.y0);
                bbox.x1 = bbox.x1.max(l.x1);
                bbox.y1 = bbox.y1.max(l.y1);
                texts.push(l.text.clone());
            }
            bbox.x0 = (bbox.x0 - 2.0).max(0.0);
            bbox.y0 = (bbox.y0 - 2.0).max(0.0);
            bbox.x1 = (bbox.x1 + 2.0).min(pd.width);
            bbox.y1 = (bbox.y1 + 2.0).min(pd.height);
            if let Ok(png) = pdf::render_crop_png(doc, pd.index, &bbox, opts.fallback_dpi) {
                let base = format!("p{:03}-formula{}", pd.index + 1, f_idx);
                f_idx += 1;
                if let Some(filename) = Some(pdf::register_bytes(registry, png, "png", pd.index, "formula", false, Some(&base))) {
                    if !filename.is_empty() {
                        registry.placements += 1;
                        pd.images.push(ImageRef {
                            filename,
                            page: pd.index,
                            bbox: (bbox.x0, bbox.y0, bbox.x1, bbox.y1),
                            alt: texts.join(" "),
                            caption: texts.join(" "),
                            is_vector: true,
                            is_formula: true,
                        });
                        for idx in group {
                            pd.lines[idx].flags.heading_skip = true;
                        }
                    }
                }
            }
        }
    }
}

pub fn associate_captions(pd: &mut PageData) {
    let candidates: Vec<usize> = pd
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            !l.flags.header_footer
                && !l.flags.table_cell
                && !l.flags.heading_skip
                && l.text.chars().count() <= 180
                && CAPTION_RE.is_match(&l.text)
        })
        .map(|(i, _)| i)
        .collect();
    for ci in candidates {
        let cl = pd.lines[ci].clone();
        let cb = Bbox { x0: cl.x0, y0: cl.y0, x1: cl.x1, y1: cl.y1 };
        let mut best: Option<(f32, Option<usize>, Option<usize>)> = None; // dist, table idx, image idx
        for (ti, t) in pd.tables.iter().enumerate() {
            let tb = &t.bbox;
            let horiz = cb.x1 >= tb.x0 - 30.0 && cb.x0 <= tb.x1 + 30.0;
            if !horiz { continue; }
            let dy = if cb.y0 >= tb.y1 { cb.y0 - tb.y1 } else if cb.y1 <= tb.y0 { tb.y0 - cb.y1 } else { 0.0 };
            if dy <= 80.0 {
                if best.as_ref().map(|b| dy < b.0).unwrap_or(true) {
                    best = Some((dy, Some(ti), None));
                }
            }
        }
        for (ii, im) in pd.images.iter().enumerate() {
            let ib = &im.bbox;
            let horiz = cb.x1 >= ib.0 - 30.0 && cb.x0 <= ib.2 + 30.0;
            if !horiz { continue; }
            let dy = if cb.y0 >= ib.3 { cb.y0 - ib.3 } else if cb.y1 <= ib.1 { ib.1 - cb.y1 } else { 0.0 };
            if dy <= 80.0 {
                if best.as_ref().map(|b| dy < b.0).unwrap_or(true) {
                    best = Some((dy, None, Some(ii)));
                }
            }
        }
        if let Some((_, ti, ii)) = best {
            if let Some(ti) = ti {
                if pd.tables[ti].caption.is_empty() {
                    pd.tables[ti].caption = cl.text.clone();
                }
            } else if let Some(ii) = ii {
                if pd.images[ii].caption.is_empty() {
                    pd.images[ii].caption = cl.text.clone();
                }
            }
            pd.lines[ci].flags.caption = true;
        }
    }
}

// ---------------------------------------------------------------------------
// Multi-column reading order
// ---------------------------------------------------------------------------

pub fn assign_reading_order(pd: &mut PageData) {
    let active: Vec<&Line> = pd
        .lines
        .iter()
        .filter(|l| {
            !l.text.is_empty()
                && !l.flags.header_footer
                && !l.flags.table_cell
                && !l.flags.caption
                && !l.flags.heading_skip
        })
        .collect();
    if active.is_empty() {
        pd.gutters.clear();
        pd.spanning_ys.clear();
        pd.num_cols = 1;
        return;
    }
    let narrow_limit = pd.width * 0.58;
    let mut intervals: Vec<(f32, f32)> = active
        .iter()
        .filter(|l| (l.x1 - l.x0) <= narrow_limit)
        .map(|l| (l.x0, l.x1))
        .collect();
    intervals.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (a, b) in intervals.iter().cloned() {
        if let Some(last) = merged.last_mut() {
            if a <= last.1 + 4.0 {
                if b > last.1 { last.1 = b; }
                continue;
            }
        }
        merged.push((a, b));
    }
    let mut gutters: Vec<(f32, f32)> = Vec::new();
    if merged.len() >= 2 {
        for k in 0..merged.len() - 1 {
            let gs = merged[k].1;
            let ge = merged[k + 1].0;
            if ge - gs < (12.0f32).max(pd.width * 0.018) { continue; }
            let left_count = intervals.iter().filter(|(_, b)| *b <= gs + 1.0).count();
            let right_count = intervals.iter().filter(|(a, _)| *a >= ge - 1.0).count();
            if left_count >= 2 && right_count >= 2 {
                gutters.push((gs, ge));
            }
        }
    }
    pd.gutters = gutters;
    pd.num_cols = pd.gutters.len() + 1;
    if pd.gutters.is_empty() {
        pd.spanning_ys.clear();
        pd.col_margins.clear();
        return;
    }
    let mut spans: Vec<f32> = Vec::new();
    for l in active.iter() {
        if pd.gutters.iter().any(|(gs, ge)| l.x0 < *ge - 1.0 && l.x1 > *gs + 1.0) {
            spans.push(l.y0);
        }
    }
    spans.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut dedup: Vec<f32> = Vec::new();
    for y in spans {
        if dedup.last().map(|v| (v - y).abs() > 2.0).unwrap_or(true) {
            dedup.push(y);
        }
    }
    pd.spanning_ys = dedup;
    // Per-column left margin for paragraph indentation in multi-column pages.
    let mut col_xs: Vec<Vec<f32>> = vec![Vec::new(); pd.num_cols];
    for l in active.iter() {
        let crossing = pd.gutters.iter().any(|(gs, ge)| l.x0 < *ge - 1.0 && l.x1 > *gs + 1.0);
        if crossing { continue; }
        let cx = (l.x0 + l.x1) * 0.5;
        let col = pd.gutters.iter().filter(|(_, ge)| cx > *ge).count();
        if col < col_xs.len() {
            col_xs[col].push(l.x0);
        }
    }
    pd.col_margins = col_xs.into_iter().map(|mut xs| {
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        if xs.is_empty() { 0.0 } else if xs.len() >= 20 { xs[xs.len() * 5 / 100] } else { xs[0] }
    }).collect();
}

pub fn reading_key(pd: &PageData, bbox: &Bbox) -> (i32, i32, i64, i64) {
    let y_key = (bbox.y0 * 100.0) as i64;
    let x_key = (bbox.x0 * 100.0) as i64;
    if pd.gutters.is_empty() {
        return (0, 0, y_key, x_key);
    }
    let crossing = pd.gutters.iter().any(|(gs, ge)| bbox.x0 < *ge - 1.0 && bbox.x1 > *gs + 1.0);
    let band = pd.spanning_ys.iter().filter(|sy| **sy < bbox.y0 - 0.5).count() as i32;
    if crossing {
        (band, pd.num_cols as i32, y_key, x_key)
    } else {
        let cx = bbox.cx();
        let col = pd.gutters.iter().filter(|(_, ge)| cx > *ge).count() as i32;
        (band, col, y_key, x_key)
    }
}

// ---------------------------------------------------------------------------
// Section text layout analysis
// ---------------------------------------------------------------------------

fn line_runs(line: &Line) -> Vec<(String, bool)> {
    spans_to_runs(&line.spans)
}

fn sorted_page_line_indices(pd: &PageData, include_excluded: bool) -> Vec<usize> {
    let mut idxs: Vec<usize> = pd
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            if l.text.is_empty() { return false; }
            if include_excluded { return true; }
            !l.flags.header_footer && !l.flags.table_cell && !l.flags.caption && !l.flags.heading_skip
        })
        .map(|(i, _)| i)
        .collect();
    idxs.sort_by(|a, b| {
        let la = &pd.lines[*a];
        let lb = &pd.lines[*b];
        let ba = Bbox { x0: la.x0, y0: la.y0, x1: la.x1, y1: la.y1 };
        let bb = Bbox { x0: lb.x0, y0: lb.y0, x1: lb.x1, y1: lb.y1 };
        reading_key(pd, &ba).cmp(&reading_key(pd, &bb))
    });
    idxs
}

fn apply_heading_skip(section: &Section, pages: &mut [PageData]) {
    if pages.is_empty() { return; }
    let target = normalize_title(&section.title);
    if target.is_empty() { return; }
    let pd = &mut pages[0];
    let mut first_indices: Vec<usize> = pd
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.text.is_empty() && !l.flags.header_footer && !l.flags.table_cell)
        .map(|(i, _)| i)
        .collect();
    first_indices.sort_by(|a, b| pd.lines[*a].y0.partial_cmp(&pd.lines[*b].y0).unwrap_or(std::cmp::Ordering::Equal)
        .then(pd.lines[*a].x0.partial_cmp(&pd.lines[*b].x0).unwrap_or(std::cmp::Ordering::Equal)));
    let mut joined = String::new();
    for (pos, idx) in first_indices.iter().take(6).enumerate() {
        let line_text = pd.lines[*idx].text.clone();
        joined.push_str(&normalize_title(&line_text));
        if joined == target {
            for k in 0..=pos {
                pd.lines[first_indices[k]].flags.heading_skip = true;
            }
            for idx2 in first_indices.iter().skip(pos + 1).take(2) {
                if BYLINE_RE.is_match(&pd.lines[*idx2].text) {
                    pd.lines[*idx2].flags.heading_skip = true;
                } else {
                    break;
                }
            }
            return;
        }
        if joined.len() > target.len() + 4 {
            return;
        }
    }
}

fn recompute_line_text(line: &mut Line) {
    let runs = spans_to_runs(&line.spans);
    line.text = runs_text(&runs);
    line.bold_start = runs.first().map(|r| r.1).unwrap_or(false);
}

fn apply_dropcaps(pages: &mut [PageData], body_size: f32, warnings: &mut Vec<String>) {
    if body_size <= 0.0 { return; }
    for pd in pages.iter_mut() {
        let n = pd.lines.len();
        let mut dc_indices: Vec<usize> = Vec::new();
        for i in 0..n {
            let l = &pd.lines[i];
            if l.flags.heading_skip || l.flags.header_footer || l.flags.table_cell { continue; }
            let char_count = l.text.chars().count();
            if l.max_size > 2.0 * body_size && char_count >= 1 && char_count <= 3 {
                dc_indices.push(i);
            }
        }
        for dc_idx in dc_indices {
            if pd.lines[dc_idx].flags.heading_skip { continue; }
            let dc = pd.lines[dc_idx].clone();
            let mut targets: Vec<usize> = (0..n)
                .filter(|i| {
                    if *i == dc_idx { return false; }
                    let l = &pd.lines[*i];
                    if l.flags.heading_skip || l.flags.header_footer || l.flags.table_cell { return false; }
                    if l.size < body_size * 0.85 || l.size > body_size * 1.15 { return false; }
                    if !(l.y0 < dc.y1 - 0.5 && l.y1 > dc.y0 + 0.5) { return false; }
                    if l.x0 <= dc.x0 + 0.5 { return false; }
                    true
                })
                .collect();
            if targets.is_empty() {
                warnings.push(format!("page {}: drop cap {:?} had no adjacent body line", pd.index + 1, dc.text));
                continue;
            }
            targets.sort_by(|a, b| pd.lines[*a].y0.partial_cmp(&pd.lines[*b].y0).unwrap_or(std::cmp::Ordering::Equal));
            let target_idx = targets[0];
            let dc_text = collapse_ws(&dc.text);
            if !dc_text.is_empty() {
                let target = &mut pd.lines[target_idx];
                target.spans.insert(0, Span {
                    text: dc_text,
                    size: body_size,
                    bold: false,
                    mono: false,
                    math: false,
                });
                recompute_line_text(target);
            }
            pd.lines[target_idx].flags.force_new = true;
            for idx in targets.iter().skip(1) {
                pd.lines[*idx].flags.drop_cont = true;
                pd.lines[*idx].flags.force_cont = true;
            }
            pd.lines[dc_idx].flags.heading_skip = true;
            for i in 0..n {
                if i == dc_idx || i == target_idx || pd.lines[i].flags.heading_skip { continue; }
                let l = &mut pd.lines[i];
                if l.size >= body_size * 0.85 && l.size <= body_size * 1.15
                    && l.x0 > dc.x0 + 0.5
                    && l.y0 < dc.y1 - 0.5 && l.y1 > dc.y0 + 0.5
                {
                    l.flags.drop_cont = true;
                    l.flags.force_cont = true;
                }
            }
        }
    }
}

fn mark_blockquote_and_scene(pages: &mut [PageData], body_size: f32) {
    let mut ordered: Vec<(usize, usize)> = Vec::new();
    for pd in pages.iter() {
        for idx in sorted_page_line_indices(pd, false) {
            ordered.push((pd.index, idx));
        }
    }
    // Scene breaks anywhere; blockquote is contiguous smaller lines at top.
    let mut seen_content = false;
    let top_quote_done = &mut false;
    let mut top_still = true;
    // We need stable page lookup by index offset: pages vector indices not zero
    // based if start_page > 1, so map by page.index.
    let mut page_map: HashMap<usize, usize> = HashMap::new();
    for (vi, pd) in pages.iter().enumerate() {
        page_map.insert(pd.index, vi);
    }
    for (page_idx, line_idx) in ordered {
        let vi = match page_map.get(&page_idx) { Some(v) => *v, None => continue };
        let l = &mut pages[vi].lines[line_idx];
        if is_scene_break(&l.text) {
            l.flags.scene = true;
            continue;
        }
        if top_still {
            if body_size > 0.0 && l.size < body_size * 0.93 && !l.flags.heading_skip && !l.flags.caption && !l.flags.table_cell {
                l.flags.blockquote = true;
            } else {
                top_still = false;
            }
        }
        seen_content = seen_content || !l.flags.blockquote;
    }
    let _ = top_quote_done;
    let _ = seen_content;
}

fn median_advance_for_page(pd: &PageData, body_size: f32) -> f32 {
    let mut ys: Vec<f32> = pd
        .lines
        .iter()
        .filter(|l| (l.size - body_size).abs() <= 0.8 && !l.flags.header_footer)
        .map(|l| l.y0)
        .collect();
    if ys.len() < 2 {
        ys = pd.lines.iter().filter(|l| !l.flags.header_footer).map(|l| l.y0).collect();
    }
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut diffs: Vec<f32> = ys.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 0.5).collect();
    if diffs.is_empty() {
        return (body_size * 1.2).max(10.0);
    }
    diffs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    diffs[diffs.len() / 2]
}

fn ends_sentence_text(text: &str) -> bool {
    let trimmed = text.trim_end();
    let stripped = trimmed.trim_end_matches(|c| {
        matches!(c, '"' | '\u{201d}' | '\u{2019}' | '\'' | ')' | ']' | '}' | '\u{00bb}')
    });
    match stripped.chars().last() {
        Some('.') | Some('!') | Some('?') => true,
        _ => false,
    }
}

fn starts_continuation_text(text: &str) -> bool {
    let mut chars = text.trim_start().chars().peekable();
    while let Some(&c) = chars.peek() {
        if matches!(c, '"' | '\'' | '\u{201c}' | '\u{201d}' | '\u{2018}' | '\u{2019}' | '(' | '[' | '{') {
            chars.next();
        } else {
            break;
        }
    }
    match chars.next() {
        Some(c) => c.is_lowercase() || matches!(c, ',' | ';' | ':' | ')' | ']' | '}' | '.' | '\u{2026}'),
        None => false,
    }
}

fn append_line_runs(target: &mut Vec<(String, bool)>, next: Vec<(String, bool)>) {
    if next.is_empty() {
        return;
    }
    if !target.is_empty() {
        let prev = runs_text(target);
        let stripped = prev.trim_end();
        let no_space = (stripped.ends_with('-') && !stripped.ends_with("--"))
            || stripped.ends_with('—')
            || stripped.ends_with('–');
        if !no_space {
            target.push((" ".to_string(), false));
        }
    }
    target.extend(next);
}

fn normalize_paragraph_runs(lines: &[Line]) -> Vec<(String, bool)> {
    let mut runs: Vec<(String, bool)> = Vec::new();
    for line in lines {
        append_line_runs(&mut runs, line_runs(line));
    }
    merge_runs(runs)
}

/// Decide whether a line is a real list item marker, avoiding prose tokens
/// such as initials/roman numerals ("I.", "P.", "G.") and footnotes/dialogue
/// asterisks sitting at the body margin.
fn detect_list_marker(line: &Line, margin: f32, body_size: f32) -> Option<(bool, usize)> {
    let body = body_size.max(1.0);
    if line.x0 > margin + 4.0 * body {
        return None;
    }
    if let Some(m) = NUMBERED_RE.find(&line.text) {
        return Some((true, m.as_str().chars().count()));
    }
    if let Some(m) = BULLET_RE.find(&line.text) {
        let marker_ch = m.as_str().chars().next().unwrap_or('*');
        let ascii_mark = matches!(marker_ch, '-' | '–' | '—' | '*');
        let indent = line.x0 - margin;
        if ascii_mark && indent < 0.5 * body {
            return None;
        }
        return Some((false, m.as_str().chars().count()));
    }
    None
}

fn line_continues_list_item(
    line: &Line,
    last: &Line,
    marker_x: f32,
    margin: f32,
    body_size: f32,
    median_advance: f32,
    same_page: bool,
) -> bool {
    if line.flags.force_new || line.flags.drop_cont {
        return false;
    }
    let body = body_size.max(1.0);
    let tol = 0.35 * body;
    let gap_ok = if same_page {
        let gap = line.y0 - last.y0;
        gap >= -1.0 && gap <= median_advance * 1.45
    } else {
        true
    };
    let last_text = last.text.trim_end();
    // Indented continuation line (classic hanging list or a continuation
    // paragraph inside the item).
    if line.x0 > marker_x + tol {
        if !gap_ok {
            return line.x0 > marker_x + 1.0 * body;
        }
        if ends_sentence_text(last_text)
            && !starts_continuation_text(&line.text)
            && line.x0 - marker_x <= 1.5 * body
        {
            return false;
        }
        return true;
    }
    // Paragraph-style list: the marker line is indented like a first-line
    // paragraph indent while wrapped continuation lines return to the margin.
    if marker_x > margin + tol
        && line.x0 < marker_x - tol
        && line.x0 <= margin + 0.9 * body
    {
        return gap_ok;
    }
    // Margin-anchored list with wrapped lines at the same left edge: only join
    // when the text is clearly mid-sentence or hyphen-broken.
    if same_page && gap_ok && line.x0 <= marker_x + tol {
        let last_open = !ends_sentence_text(last_text);
        let hyphen_break = (last_text.ends_with('-') && !last_text.ends_with("--"))
            || last_text.ends_with('—')
            || last_text.ends_with('–');
        if hyphen_break
            || last_text.ends_with(',')
            || (last_open && starts_continuation_text(&line.text))
        {
            return true;
        }
    }
    false
}

fn strip_leading_chars(runs: &[(String, bool)], mut n_chars: usize) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for (text, bold) in runs {
        if n_chars == 0 {
            out.push((text.clone(), *bold));
            continue;
        }
        let mut kept = String::new();
        for ch in text.chars() {
            if n_chars > 0 {
                n_chars -= 1;
            } else {
                kept.push(ch);
            }
        }
        if !kept.is_empty() {
            out.push((kept, *bold));
        }
    }
    // Trim leading whitespace from first run.
    if let Some(first) = out.first_mut() {
        first.0 = first.0.trim_start().to_string();
    }
    merge_runs(out)
}

pub fn scan_section_pages(
    pdfium: &Pdfium,
    doc: &PdfDocument,
    section: &Section,
    registry: &mut ImageRegistry,
    warnings: &mut Vec<String>,
    opts: &Options,
) -> Result<Vec<PageData>, String> {
    let page_count = doc.pages().len() as usize;
    let mut pages: Vec<PageData> = Vec::new();
    for page_idx in (section.start_page - 1)..(section.end_page - 1).min(page_count) {
        let page = doc.pages().get(page_idx as i32).map_err(|e| format!("page {}: {:?}", page_idx + 1, e))?;
        let (width, height) = pdf::page_size(&page);
        let lines = pdf::extract_lines(&page, page_idx, height)?;
        let objs = pdf::extract_objects(doc, &page, page_idx, height, registry, warnings);
        let pd = PageData {
            index: page_idx,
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
        };
        pages.push(pd);
    }

    remove_running_headers_footers(&mut pages);

    for pd in pages.iter_mut() {
        let text_chars: usize = pd.lines.iter().filter(|l| !l.flags.header_footer)
            .map(|l| l.text.chars().filter(|c| !c.is_whitespace()).count()).sum();
        let trigger = match opts.ai_fallback.as_str() {
            "never" => false,
            "always" => true,
            _ => text_chars < 40,
        };
        if trigger && (opts.ai_command.is_some() || opts.ai_backend.is_some()) {
            if let Some(items) = crate::ai::run_ai_fallback(pdfium, doc, pd.index, registry, warnings, opts) {
                if !items.is_empty() {
                    pd.ai_items = items;
                    pd.lines.clear();
                    pd.images.clear();
                    pd.tables.clear();
                    pd.paths.clear();
                    continue;
                }
            }
        }
        // If AI fallback is not configured, a textless page with no raster
        // image is rendered deterministically inside detect_vector_figures.
        detect_tables(pd);
    }
    for pd in pages.iter_mut() {
        if !pd.ai_items.is_empty() { continue; }
        detect_vector_figures_and_formulas(doc, pd, registry, warnings, opts);
        associate_captions(pd);
        assign_reading_order(pd);
    }
    Ok(pages)
}

pub fn build_section_content(
    section: &mut Section,
    mut pages: Vec<PageData>,
    warnings: &mut Vec<String>,
    extra_items: Vec<Item>,
) {
    if pages.is_empty() {
        section.empty_range = true;
        section.items = extra_items;
        return;
    }
    // Body size: character-weighted most common font size.
    let mut size_hist: HashMap<i32, usize> = HashMap::new();
    let mut total_hist: HashMap<i32, usize> = HashMap::new();
    for pd in pages.iter() {
        for line in pd.lines.iter() {
            if line.flags.header_footer || line.flags.table_cell { continue; }
            for sp in line.spans.iter() {
                let n = sp.text.chars().filter(|c| !c.is_whitespace()).count();
                if n == 0 { continue; }
                let key = (sp.size * 10.0).round() as i32;
                *size_hist.entry(key).or_insert(0) += n;
                *total_hist.entry(key).or_insert(0) += n;
            }
        }
    }
    let body_size_key = size_hist.into_iter().max_by_key(|(k, v)| (*v, -(*k - 150).abs())).map(|(k, _)| k);
    let body_size = if let Some(k) = body_size_key {
        k as f32 / 10.0
    } else {
        let any = total_hist.into_iter().max_by_key(|(_, v)| *v).map(|(k, _)| k);
        any.map(|k| k as f32 / 10.0).unwrap_or(12.0)
    };
    section.body_size = body_size;

    apply_heading_skip(section, &mut pages);
    apply_dropcaps(&mut pages, body_size, warnings);
    mark_blockquote_and_scene(&mut pages, body_size);

    // Margin, hanging-indent style, median advances.
    let page_width = pages[0].width;
    let body_lines: Vec<&Line> = pages
        .iter()
        .flat_map(|pd| pd.lines.iter())
        .filter(|l| {
            (l.size - body_size).abs() <= 0.8
                && !l.text.is_empty()
                && !l.flags.header_footer
                && !l.flags.table_cell
                && !l.flags.caption
                && !l.flags.heading_skip
                && !l.flags.blockquote
                && !l.flags.scene
        })
        .collect();
    let mut xs: Vec<f32> = body_lines.iter().filter(|l| l.x0 < page_width * 0.6).map(|l| l.x0).collect();
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let margin = if xs.len() >= 20 {
        xs[xs.len() * 5 / 100]
    } else if let Some(first) = xs.first() {
        *first
    } else {
        0.0
    };
    section.margin = margin;
    let body_like: Vec<&Line> = pages
        .iter()
        .flat_map(|pd| pd.lines.iter())
        .filter(|l| {
            (l.size - body_size).abs() <= 0.8
                && !l.text.is_empty()
                && !l.flags.header_footer
                && !l.flags.table_cell
                && !l.flags.caption
                && !l.flags.heading_skip
                && !l.flags.blockquote
                && !l.flags.scene
                && l.x0 < page_width * 0.75
        })
        .collect();
    let flush: Vec<&&Line> = body_like.iter().filter(|l| l.x0 <= margin + 3.0).collect();
    let indented: Vec<&&Line> = body_like.iter().filter(|l| l.x0 > margin + 3.0).collect();
    let bold_flush = flush.iter().filter(|l| l.bold_start).count();
    let qa_flush = flush.iter().filter(|l| is_speaker_label(&l.text)).count();
    let mut hanging = false;
    let mut hanging_kind = String::new();
    if !indented.is_empty() && flush.len() >= 3 {
        if qa_flush >= 3 && qa_flush * 2 >= flush.len() {
            hanging = true;
            hanging_kind = "qa".to_string();
        } else if bold_flush >= 3
            && bold_flush * 5 >= flush.len()
            && indented.len() * 100 >= body_like.len() * 15
        {
            hanging = true;
            hanging_kind = "bold".to_string();
        }
    }
    section.hanging = hanging;
    section.hanging_kind = hanging_kind.clone();
    let indent_threshold = margin + 1.12 * body_size;
    for pd in pages.iter_mut() {
        pd.median_advance = median_advance_for_page(pd, body_size);
    }
    // Clearly separable footnotes: small text at the bottom of a page,
    // introduced by a conventional footnote marker (*, dagger, or number.).
    for pd in pages.iter_mut() {
        let min_size = body_size * 0.45;
        let max_size = body_size * 0.82;
        let mut in_footnote = false;
        for line in pd.lines.iter_mut() {
            if line.text.is_empty()
                || line.flags.header_footer
                || line.flags.table_cell
                || line.flags.caption
                || line.flags.heading_skip
                || line.flags.blockquote
                || line.flags.scene
            {
                in_footnote = false;
                continue;
            }
            let small_bottom = line.size >= min_size && line.size < max_size && line.y0 > pd.height * 0.68;
            if !small_bottom {
                in_footnote = false;
                continue;
            }
            let first = line.text.chars().next().unwrap_or(' ');
            let starts_marker = matches!(first, '*' | '†' | '‡' | '§' | '¶')
                || (first.is_ascii_digit() && {
                    let rest: String = line.text.chars().take(5).collect();
                    rest.contains('.') || rest.contains(')')
                });
            if starts_marker {
                in_footnote = true;
            }
            if in_footnote {
                line.flags.footnote = true;
            }
        }
    }

    let mut items: Vec<Item> = extra_items;
    let mut current_lines: Vec<Line> = Vec::new();
    let mut blockquote_lines: Vec<Vec<(String, bool)>> = Vec::new();
    // Lists are collected flat with their marker x-position, then nested into
    // `ListBlock` trees when flushed.
    #[derive(Clone)]
    struct RawListItem {
        x0: f32,
        ordered: bool,
        runs: Vec<(String, bool)>,
    }
    struct PendingList {
        root_x: f32,
        root_ordered: bool,
        entries: Vec<RawListItem>,
        last_line: Line,
    }
    fn parse_list_block(
        entries: &[RawListItem],
        start: usize,
        base_x: f32,
        tol: f32,
    ) -> (ListBlock, usize) {
        let mut block = ListBlock { ordered: entries[start].ordered, items: Vec::new() };
        let mut i = start;
        while i < entries.len() {
            let e = &entries[i];
            if e.x0 + tol < base_x {
                break;
            }
            if e.x0 > base_x + tol {
                if let Some(last) = block.items.last_mut() {
                    let (child, next) = parse_list_block(entries, i, e.x0, tol);
                    last.children.push(child);
                    i = next;
                    continue;
                }
            }
            if e.ordered != block.ordered && i > start {
                break;
            }
            block.items.push(ListItem { runs: e.runs.clone(), children: Vec::new() });
            i += 1;
        }
        (block, i)
    }
    let mut list_state: Option<PendingList> = None;
    let mut code_lines: Vec<String> = Vec::new();
    let mut footnote_lines: Vec<Vec<(String, bool)>> = Vec::new();
    let mut prev_line: Option<Line> = None;

    macro_rules! flush_paragraph {
        () => {
            if !current_lines.is_empty() {
                let runs = normalize_paragraph_runs(&current_lines);
                if !runs.is_empty() && !runs_text(&runs).trim().is_empty() {
                    items.push(Item::Paragraph { runs });
                }
                current_lines.clear();
            }
        };
    }
    macro_rules! flush_blockquote {
        () => {
            if !blockquote_lines.is_empty() {
                items.push(Item::Blockquote { lines: std::mem::take(&mut blockquote_lines) });
            }
        };
    }
    macro_rules! flush_list {
        () => {
            if let Some(pending) = list_state.take() {
                if !pending.entries.is_empty() {
                    let tol = (0.45 * body_size).max(2.0);
                    let (block, _) = parse_list_block(
                        &pending.entries,
                        0,
                        pending.entries[0].x0,
                        tol,
                    );
                    if !block.items.is_empty() {
                        items.push(Item::List(block));
                    }
                }
            }
        };
    }
    macro_rules! flush_code {
        () => {
            if !code_lines.is_empty() {
                items.push(Item::Code { text: code_lines.join("\n") });
                code_lines.clear();
            }
        };
    }
    macro_rules! flush_footnote {
        () => {
            if !footnote_lines.is_empty() {
                items.push(Item::Footnote { lines: std::mem::take(&mut footnote_lines) });
            }
        };
    }

    for pd in pages.iter() {
        if !pd.ai_items.is_empty() {
            flush_paragraph!();
            flush_blockquote!();
            flush_list!();
            flush_code!();
            for item in pd.ai_items.iter() {
                items.push(item.clone());
            }
            prev_line = None;
            continue;
        }
        // Build page events.
        enum Ev {
            Line(Line),
            Image(ImageRef),
            Table(TableBlock),
        }
        let mut events: Vec<( (i32, i32, i64, i64), Ev)> = Vec::new();
        for line in pd.lines.iter() {
            if line.text.is_empty()
                || line.flags.header_footer
                || line.flags.table_cell
                || line.flags.caption
                || line.flags.heading_skip
            {
                continue;
            }
            let bbox = Bbox { x0: line.x0, y0: line.y0, x1: line.x1, y1: line.y1 };
            events.push((reading_key(pd, &bbox), Ev::Line(line.clone())));
        }
        for img in pd.images.iter() {
            let bbox = Bbox { x0: img.bbox.0, y0: img.bbox.1, x1: img.bbox.2, y1: img.bbox.3 };
            events.push((reading_key(pd, &bbox), Ev::Image(img.clone())));
        }
        for table in pd.tables.iter() {
            events.push((reading_key(pd, &table.bbox), Ev::Table(table.clone())));
        }
        events.sort_by(|a, b| a.0.cmp(&b.0));

        for (_, ev) in events {
            match ev {
                Ev::Image(img) => {
                    flush_paragraph!();
                    flush_blockquote!();
                    flush_list!();
                    flush_code!();
                    flush_footnote!();
                    if img.is_formula {
                        items.push(Item::Formula { filename: img.filename, text: img.caption });
                    } else {
                        items.push(Item::Image {
                            filename: img.filename,
                            caption: img.caption,
                            alt: img.alt,
                        });
                    }
                    prev_line = None;
                }
                Ev::Table(table) => {
                    flush_paragraph!();
                    flush_blockquote!();
                    flush_list!();
                    flush_code!();
                    flush_footnote!();
                    items.push(Item::Table {
                        rows: table.rows,
                        has_header: table.has_header,
                        caption: table.caption,
                    });
                    prev_line = None;
                }
                Ev::Line(line) => {
                    if line.flags.footnote {
                        flush_paragraph!();
                        flush_blockquote!();
                        flush_list!();
                        flush_code!();
                        footnote_lines.push(line_runs(&line));
                        prev_line = None;
                        continue;
                    } else {
                        flush_footnote!();
                    }
                    if line.flags.scene {
                        flush_paragraph!();
                        flush_blockquote!();
                        flush_list!();
                        flush_code!();
                        items.push(Item::SceneBreak);
                        prev_line = None;
                        continue;
                    }
                    if line.flags.blockquote {
                        flush_paragraph!();
                        flush_list!();
                        flush_code!();
                        blockquote_lines.push(line_runs(&line));
                        prev_line = Some(line);
                        continue;
                    }
                    flush_blockquote!();

                    // Code block (monospace).
                    if line.mono && !line.flags.heading_skip {
                        flush_paragraph!();
                        flush_list!();
                        code_lines.push(line.text.clone());
                        prev_line = Some(line);
                        continue;
                    } else {
                        flush_code!();
                    }

                    // List item detection (flat entries; nested on flush).
                    if let Some((is_ordered, marker_chars)) =
                        detect_list_marker(&line, margin, body_size)
                    {
                        flush_paragraph!();
                        flush_code!();
                        let runs = strip_leading_chars(&line_runs(&line), marker_chars);
                        let tol = (0.45 * body_size).max(2.0);
                        let start_new_list = match list_state.as_ref() {
                            Some(st) => {
                                (line.x0 - st.root_x).abs() <= tol
                                    && st.root_ordered != is_ordered
                            }
                            None => false,
                        };
                        if start_new_list {
                            flush_list!();
                        }
                        match list_state.as_mut() {
                            Some(st) => {
                                st.entries.push(RawListItem {
                                    x0: line.x0,
                                    ordered: is_ordered,
                                    runs,
                                });
                                st.last_line = line.clone();
                            }
                            None => {
                                list_state = Some(PendingList {
                                    root_x: line.x0,
                                    root_ordered: is_ordered,
                                    entries: vec![RawListItem {
                                        x0: line.x0,
                                        ordered: is_ordered,
                                        runs,
                                    }],
                                    last_line: line.clone(),
                                });
                            }
                        }
                        prev_line = Some(line);
                        continue;
                    } else if let Some(st) = list_state.as_ref() {
                        let last_x = st.entries.last().map(|e| e.x0).unwrap_or(st.root_x);
                        let median_adv = pd.median_advance.max(body_size * 0.8);
                        let same_page = st.last_line.page == line.page;
                        let continues = line_continues_list_item(
                            &line,
                            &st.last_line,
                            last_x,
                            margin,
                            body_size,
                            median_adv,
                            same_page,
                        );
                        if continues {
                            let runs = line_runs(&line);
                            let pending = list_state.as_mut().unwrap();
                            if let Some(last) = pending.entries.last_mut() {
                                append_line_runs(&mut last.runs, runs);
                            }
                            pending.last_line = line.clone();
                            prev_line = Some(line);
                            continue;
                        } else {
                            flush_list!();
                        }
                    }

                    // Font-size heading heuristic (outline heading already emitted).
                    let char_count = line.text.chars().count();
                    let is_large_heading = line.max_size <= body_size * 2.0
                        && line.size > body_size * 1.25
                        && char_count <= 120
                        && (line.bold_start
                            || line.x0 > margin + 2.0 * body_size
                            || line.size > body_size * 1.5 && char_count <= 60);
                    if is_large_heading && !line.flags.force_new {
                        flush_paragraph!();
                        let level = ((section.depth + 3).min(6)) as u8;
                        items.push(Item::Heading { level, text: line.text.clone() });
                        prev_line = None;
                        continue;
                    }

                    // Paragraph reflow rules.
                    let mut start_new = false;
                    if current_lines.is_empty() {
                        start_new = true;
                    } else if line.flags.force_new {
                        start_new = true;
                    } else if line.flags.drop_cont || line.flags.force_cont {
                        start_new = false;
                    } else {
                        let same_page = prev_line.as_ref().map(|p| p.page == line.page).unwrap_or(false);
                        let col_of = |pd_ref: &PageData, l: &Line| -> Option<usize> {
                            if pd_ref.gutters.is_empty() { return Some(0); }
                            if pd_ref.gutters.iter().any(|(gs, ge)| l.x0 < *ge - 1.0 && l.x1 > *gs + 1.0) {
                                return None;
                            }
                            let cx = (l.x0 + l.x1) * 0.5;
                            Some(pd_ref.gutters.iter().filter(|(_, ge)| cx > *ge).count())
                        };
                        let cur_col = col_of(pd, &line);
                        let prev_col = prev_line.as_ref().and_then(|p| if p.page == line.page { col_of(pd, p) } else { None });
                        let col_changed = same_page && cur_col.is_some() && prev_col.is_some() && cur_col != prev_col;
                        let eff_margin = if !pd.col_margins.is_empty() {
                            cur_col.and_then(|c| pd.col_margins.get(c).copied()).unwrap_or(margin)
                        } else {
                            margin
                        };
                        let mut gap_new = col_changed;
                        if same_page {
                            if let Some(p) = prev_line.as_ref() {
                                let gap = line.y0 - p.y0;
                                if gap < -1.0 || gap > pd.median_advance * 1.35 {
                                    gap_new = true;
                                }
                            }
                        }
                        if hanging {
                            let is_flush = line.x0 <= eff_margin + 3.0;
                            let starts_marker = line.bold_start
                                || (hanging_kind == "qa" && is_speaker_label(&line.text));
                            let prev_indented = prev_line.as_ref().map(|p| {
                                p.page == line.page
                                    && p.x0 > eff_margin + 3.0
                                    && !p.flags.drop_cont
                                    && !p.flags.force_cont
                            }).unwrap_or(false);
                            if starts_marker || gap_new {
                                start_new = true;
                            } else if is_flush && (prev_line.is_none() || !same_page || prev_indented) {
                                start_new = true;
                            } else {
                                start_new = false;
                            }
                        } else {
                            let indented = line.x0 > eff_margin + 1.12 * body_size;
                            let prev_centered = prev_line.as_ref().map(|p| {
                                let pm = if !pd.col_margins.is_empty() {
                                    prev_col.and_then(|c| pd.col_margins.get(c).copied()).unwrap_or(margin)
                                } else {
                                    margin
                                };
                                p.x0 > pm + 4.0 * body_size
                            }).unwrap_or(false);
                            start_new = gap_new || indented || prev_centered;
                        }
                        // Wrapped lines in unindented/special blocks (centered
                        // copyright lines, transcripts, poems/quotes) must stay
                        // in the same paragraph when the previous line ended
                        // mid-sentence, unless a new speaker/label or a clear
                        // vertical gap starts a fresh block.
                        if line.flags.force_new || is_speaker_label(&line.text) {
                            start_new = true;
                        } else if let Some(p) = prev_line.as_ref() {
                            let gap_fine = if p.page == line.page {
                                let gap = line.y0 - p.y0;
                                gap >= -1.0 && gap <= pd.median_advance * 1.4
                            } else {
                                true
                            };
                            let prev_text = p.text.trim_end();
                            let hyphen_break =
                                (prev_text.ends_with('-') && !prev_text.ends_with("--"))
                                    || prev_text.ends_with('—')
                                    || prev_text.ends_with('–');
                            let mid_sentence_continuation = !ends_sentence_text(prev_text)
                                && (starts_continuation_text(&line.text)
                                    || prev_text.ends_with(',')
                                    || prev_text.ends_with(';')
                                    || prev_text.ends_with(':')
                                    || prev_text.ends_with('('));
                            if gap_fine && (hyphen_break || mid_sentence_continuation) {
                                start_new = false;
                            }
                        }
                    }
                    if start_new {
                        flush_paragraph!();
                        current_lines.push(line.clone());
                    } else {
                        current_lines.push(line.clone());
                    }
                    prev_line = Some(line);
                }
            }
        }
    }
    flush_paragraph!();
    flush_blockquote!();
    flush_list!();
    flush_code!();
    flush_footnote!();
    section.items = items;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contents_title_matching_is_case_and_space_insensitive() {
        assert!(is_contents_title("Contents"));
        assert!(is_contents_title("Table of Contents"));
        assert!(is_contents_title("  table   of  CONTENTS "));
        assert!(!is_contents_title("Contents of the Appendix"));
        assert!(!is_contents_title("Chapter Contents"));
        assert!(!is_contents_title(""));
    }
}
