//! Minimal self-contained PDF writer for tests.
//!
//! It emits original PDFs using only raw PDF objects/streams and the standard
//! Type 1 fonts (Helvetica/Times/Courier + bold, Symbol).  Coordinates given to
//! the page writer use a top-left origin (y grows downwards) to make layout
//! tests easy to read; they are converted to PDF user space internally.
//! Every non-ASCII character in a regular font is mapped through a per-font
//! `/ToUnicode` CMap, so tests can express Unicode text (ligatures, NBSP,
//! soft hyphens, curly quotes, Greek, Cyrillic, ...) directly in Rust string
//! literals while rendering with standard fonts.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Font {
    Helvetica,
    HelveticaBold,
    Times,
    TimesBold,
    Courier,
    CourierBold,
    Symbol,
}

impl Font {
    pub fn base_name(self) -> &'static str {
        match self {
            Font::Helvetica => "Helvetica",
            Font::HelveticaBold => "Helvetica-Bold",
            Font::Times => "Times-Roman",
            Font::TimesBold => "Times-Bold",
            Font::Courier => "Courier",
            Font::CourierBold => "Courier-Bold",
            Font::Symbol => "Symbol",
        }
    }

    fn resource(self) -> String {
        format!("F{}", self as usize + 1)
    }

    fn is_symbol(self) -> bool {
        matches!(self, Font::Symbol)
    }
}

#[derive(Clone, Debug)]
pub struct PageOptions {
    pub width: f32,
    pub height: f32,
    pub media_box: Option<[f32; 4]>,
    pub crop_box: Option<[f32; 4]>,
    pub rotate: i32,
}

impl PageOptions {
    pub fn new(width: f32, height: f32) -> Self {
        PageOptions { width, height, media_box: None, crop_box: None, rotate: 0 }
    }

    pub fn rotate(mut self, degrees: i32) -> Self {
        self.rotate = degrees;
        self
    }

    pub fn crop_box(mut self, b: [f32; 4]) -> Self {
        self.crop_box = Some(b);
        self
    }

    pub fn media_box(mut self, b: [f32; 4]) -> Self {
        self.media_box = Some(b);
        self
    }
}

#[derive(Clone, Debug)]
pub struct OutlineEntry {
    pub level: usize,
    pub title: String,
    pub page: usize, // 1-based
}

impl OutlineEntry {
    pub fn new(level: usize, title: impl Into<String>, page: usize) -> Self {
        OutlineEntry { level, title: title.into(), page }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageId(usize);

#[derive(Clone, Debug)]
enum ImageData {
    RgbFlate { width: u32, height: u32, rgb: Vec<u8> },
    Jpeg { width: u32, height: u32, data: Vec<u8> },
}

#[derive(Clone, Debug)]
enum Op {
    Text {
        x: f32,
        baseline_y: f32,
        size: f32,
        runs: Vec<(Font, String)>,
    },
    FillRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: [f32; 3],
    },
    StrokeRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        width: f32,
        color: [f32; 3],
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: [f32; 3],
    },
    Polyline {
        points: Vec<(f32, f32)>,
        closed: bool,
        width: f32,
        color: [f32; 3],
    },
    Bezier {
        start: (f32, f32),
        c1: (f32, f32),
        c2: (f32, f32),
        end: (f32, f32),
        width: f32,
        color: [f32; 3],
    },
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
        width: f32,
        color: [f32; 3],
    },
    Image {
        image: ImageId,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
}

#[derive(Clone, Debug)]
struct PageSpec {
    opts: PageOptions,
    ops: Vec<Op>,
}

pub struct PageWriter {
    width: f32,
    height: f32,
    ops: Vec<Op>,
}

impl PageWriter {
    pub fn text(&mut self, x: f32, baseline_y: f32, size: f32, font: Font, text: impl AsRef<str>) {
        self.runs(x, baseline_y, size, &[(font, text.as_ref())]);
    }

    pub fn runs(&mut self, x: f32, baseline_y: f32, size: f32, runs: &[(Font, &str)]) {
        let runs: Vec<(Font, String)> = runs
            .iter()
            .filter(|(_, s)| !s.is_empty())
            .map(|(f, s)| (*f, (*s).to_string()))
            .collect();
        if runs.is_empty() {
            return;
        }
        self.ops.push(Op::Text { x, baseline_y, size, runs });
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 3]) {
        self.ops.push(Op::FillRect { x, y, w, h, color });
    }

    pub fn stroke_rect(&mut self, x: f32, y: f32, w: f32, h: f32, width: f32, color: [f32; 3]) {
        self.ops.push(Op::StrokeRect { x, y, w, h, width, color });
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: [f32; 3]) {
        self.ops.push(Op::Line { x1, y1, x2, y2, width, color });
    }

    pub fn polyline(&mut self, points: &[(f32, f32)], closed: bool, width: f32, color: [f32; 3]) {
        self.ops.push(Op::Polyline { points: points.to_vec(), closed, width, color });
    }

    pub fn bezier(
        &mut self,
        start: (f32, f32),
        c1: (f32, f32),
        c2: (f32, f32),
        end: (f32, f32),
        width: f32,
        color: [f32; 3],
    ) {
        self.ops.push(Op::Bezier { start, c1, c2, end, width, color });
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, width: f32, color: [f32; 3]) {
        self.ops.push(Op::Circle { cx, cy, r, width, color });
    }

    pub fn image(&mut self, image: ImageId, x: f32, y: f32, w: f32, h: f32) {
        self.ops.push(Op::Image { image, x, y, w, h });
    }
}

pub struct PdfBuilder {
    pages: Vec<PageSpec>,
    images: Vec<ImageData>,
    outline: Vec<OutlineEntry>,
    info: BTreeMap<String, String>,
    version: String,
}

impl Default for PdfBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl PdfBuilder {
    pub fn new() -> Self {
        PdfBuilder {
            pages: Vec::new(),
            images: Vec::new(),
            outline: Vec::new(),
            info: BTreeMap::new(),
            version: "1.7".to_string(),
        }
    }

    pub fn add_page(&mut self, width: f32, height: f32, f: impl FnOnce(&mut PageWriter)) -> usize {
        self.add_page_with(PageOptions::new(width, height), f)
    }

    pub fn add_page_with(&mut self, opts: PageOptions, f: impl FnOnce(&mut PageWriter)) -> usize {
        let mut writer = PageWriter { width: opts.width, height: opts.height, ops: Vec::new() };
        f(&mut writer);
        let index = self.pages.len();
        self.pages.push(PageSpec { opts, ops: writer.ops });
        index
    }

    /// Add a raster image encoded as raw RGB samples, compressed as a zlib
    /// (FlateDecode) stream — the same image representation a PNG would use
    /// inside a PDF.
    pub fn add_rgb_image(&mut self, width: u32, height: u32, rgb: &[u8]) -> ImageId {
        assert_eq!(rgb.len(), width as usize * height as usize * 3, "RGB image size mismatch");
        let id = ImageId(self.images.len());
        self.images.push(ImageData::RgbFlate { width, height, rgb: rgb.to_vec() });
        id
    }

    /// Add a JPEG byte stream embedded verbatim with `/DCTDecode`.
    pub fn add_jpeg_image(&mut self, width: u32, height: u32, jpeg: &[u8]) -> ImageId {
        let id = ImageId(self.images.len());
        self.images.push(ImageData::Jpeg { width, height, data: jpeg.to_vec() });
        id
    }

    pub fn set_outline(&mut self, entries: Vec<OutlineEntry>) {
        self.outline = entries;
    }

    pub fn metadata(&mut self, title: impl Into<String>, author: impl Into<String>) {
        self.info.insert("Title".to_string(), title.into());
        self.info.insert("Author".to_string(), author.into());
    }

    pub fn set_info(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.info.insert(key.into(), value.into());
    }

    pub fn finish(self) -> Vec<u8> {
        let PdfBuilder { pages, images, outline, info, version } = self;

        // ---- Build per-font character encodings + ToUnicode CMaps ----
        let mut used_chars: BTreeMap<Font, BTreeSet<char>> = BTreeMap::new();
        for page in &pages {
            for op in &page.ops {
                if let Op::Text { runs, .. } = op {
                    for (font, text) in runs {
                        let set = used_chars.entry(*font).or_default();
                        for ch in text.chars() {
                            set.insert(ch);
                        }
                    }
                }
            }
        }
        let mut encoders: BTreeMap<Font, FontEncoding> = BTreeMap::new();
        for (font, chars) in &used_chars {
            encoders.insert(*font, FontEncoding::build(*font, chars));
        }

        let mut objects: Vec<Vec<u8>> = Vec::new();
        let add_obj = |objects: &mut Vec<Vec<u8>>, data: Vec<u8>| -> u32 {
            objects.push(data);
            objects.len() as u32
        };

        // Font objects.
        let mut font_obj_ids: BTreeMap<Font, u32> = BTreeMap::new();
        for (font, enc) in &encoders {
            let mut dict = format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{} /Encoding /WinAnsiEncoding",
                font.base_name()
            );
            if !enc.is_symbol && !enc.code_to_char.is_empty() {
                let cmap_bytes = build_tounicode_cmap(&enc.code_to_char);
                let stream = format!(
                    "<< /Length {} >>\nstream\n{}\nendstream",
                    cmap_bytes.len(),
                    String::from_utf8(cmap_bytes).expect("ascii cmap")
                );
                let cmap_id = add_obj(&mut objects, stream.into_bytes());
                dict.push_str(&format!(" /ToUnicode {} 0 R", cmap_id));
            }
            dict.push_str(" >>");
            let id = add_obj(&mut objects, dict.into_bytes());
            font_obj_ids.insert(*font, id);
        }

        // Image XObjects.
        let mut image_obj_ids: Vec<u32> = Vec::new();
        for img in &images {
            let (dict, data): (String, Vec<u8>) = match img {
                ImageData::RgbFlate { width, height, rgb } => {
                    let compressed = zlib_store(rgb);
                    (
                        format!(
                            "<< /Type /XObject /Subtype /Image /Width {} /Height {} \
                             /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>",
                            width,
                            height,
                            compressed.len()
                        ),
                        compressed,
                    )
                }
                ImageData::Jpeg { width, height, data } => (
                    format!(
                        "<< /Type /XObject /Subtype /Image /Width {} /Height {} \
                         /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>",
                        width,
                        height,
                        data.len()
                    ),
                    data.clone(),
                ),
            };
            let mut stream = dict.into_bytes();
            stream.extend_from_slice(b"\nstream\n");
            stream.extend_from_slice(&data);
            stream.extend_from_slice(b"\nendstream");
            image_obj_ids.push(add_obj(&mut objects, stream));
        }

        // Pages tree placeholder object.
        let pages_id = add_obj(&mut objects, Vec::new());
        let mut page_ids: Vec<u32> = Vec::new();
        for page in &pages {
            let mut content = String::new();
            let mut used_fonts: BTreeSet<Font> = BTreeSet::new();
            let mut used_images: BTreeSet<usize> = BTreeSet::new();
            for op in &page.ops {
                emit_op(
                    op,
                    page.opts.height,
                    &encoders,
                    &mut used_fonts,
                    &mut used_images,
                    &mut content,
                );
            }
            let content_bytes = content.into_bytes();
            let mut stream = format!("<< /Length {} >>\nstream\n", content_bytes.len()).into_bytes();
            stream.extend_from_slice(&content_bytes);
            stream.extend_from_slice(b"\nendstream");
            let content_id = add_obj(&mut objects, stream);

            let mut font_res = String::new();
            for f in &used_fonts {
                let id = font_obj_ids.get(f).expect("font object");
                write!(font_res, "/{} {} 0 R ", f.resource(), id).unwrap();
            }
            let mut xobj_res = String::new();
            for idx in &used_images {
                let id = image_obj_ids[*idx];
                write!(xobj_res, "/Im{} {} 0 R ", idx, id).unwrap();
            }
            let mut resources = String::from("<< ");
            if !font_res.is_empty() {
                write!(resources, "/Font << {}>> ", font_res).unwrap();
            }
            if !xobj_res.is_empty() {
                write!(resources, "/XObject << {}>> ", xobj_res).unwrap();
            }
            resources.push_str(">>");

            let media = page.opts.media_box.unwrap_or([
                0.0,
                0.0,
                page.opts.width,
                page.opts.height,
            ]);
            let mut dict = format!(
                "<< /Type /Page /Parent {} 0 R /MediaBox [{} {} {} {}] /Resources {} /Contents {} 0 R",
                pages_id,
                fmt_num(media[0]),
                fmt_num(media[1]),
                fmt_num(media[2]),
                fmt_num(media[3]),
                resources,
                content_id
            );
            if let Some(cb) = page.opts.crop_box {
                write!(
                    dict,
                    " /CropBox [{} {} {} {}]",
                    fmt_num(cb[0]),
                    fmt_num(cb[1]),
                    fmt_num(cb[2]),
                    fmt_num(cb[3])
                )
                .unwrap();
            }
            if page.opts.rotate != 0 {
                write!(dict, " /Rotate {}", page.opts.rotate).unwrap();
            }
            dict.push_str(" >>");
            page_ids.push(add_obj(&mut objects, dict.into_bytes()));
        }
        {
            let kids = page_ids
                .iter()
                .map(|id| format!("{} 0 R", id))
                .collect::<Vec<_>>()
                .join(" ");
            objects[(pages_id - 1) as usize] =
                format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids, page_ids.len()).into_bytes();
        }

        // Outline tree.
        let mut outlines_ref: Option<u32> = None;
        if !outline.is_empty() {
            outlines_ref = Some(build_outlines(&outline, &page_ids, &mut objects));
        }

        // Info dictionary.
        let mut info_ref: Option<u32> = None;
        if !info.is_empty() {
            let mut dict = String::from("<< ");
            for (k, v) in &info {
                write!(dict, "/{} {} ", k, pdf_text_string(v)).unwrap();
            }
            dict.push_str(">>");
            info_ref = Some(add_obj(&mut objects, dict.into_bytes()));
        }

        // Catalog.
        let mut cat = format!("<< /Type /Catalog /Pages {} 0 R", pages_id);
        if let Some(oid) = outlines_ref {
            write!(cat, " /Outlines {} 0 R /PageMode /UseOutlines", oid).unwrap();
        }
        cat.push_str(" >>");
        let catalog_id = add_obj(&mut objects, cat.into_bytes());

        // Serialize.
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(format!("%PDF-{}\n", version).as_bytes());
        out.extend_from_slice(b"%\xE2\xE3\xCF\xD3\n");
        let mut offsets: Vec<usize> = Vec::with_capacity(objects.len());
        for (i, obj) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(obj);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_pos = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for off in &offsets {
            out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
        }
        let mut trailer = format!("<< /Size {} /Root {} 0 R", objects.len() + 1, catalog_id);
        if let Some(info_id) = info_ref {
            write!(trailer, " /Info {} 0 R", info_id).unwrap();
        }
        trailer.push_str(" >>");
        out.extend_from_slice(b"trailer\n");
        out.extend_from_slice(trailer.as_bytes());
        out.extend_from_slice(format!("\nstartxref\n{}\n%%EOF\n", xref_pos).as_bytes());
        out
    }
}

fn build_outlines(
    entries: &[OutlineEntry],
    page_ids: &[u32],
    objects: &mut Vec<Vec<u8>>,
) -> u32 {
    struct Node {
        title: String,
        page_id: u32,
        parent: Option<usize>,
        children: Vec<usize>,
    }
    let mut nodes: Vec<Node> = Vec::new();
    let mut roots: Vec<usize> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for e in entries {
        while stack.len() >= e.level.max(1) {
            stack.pop();
        }
        let parent = stack.last().copied();
        let page_idx = e.page.max(1).min(page_ids.len().max(1)) - 1;
        let page_id = page_ids.get(page_idx).copied().unwrap_or(0);
        let idx = nodes.len();
        nodes.push(Node {
            title: e.title.clone(),
            page_id,
            parent,
            children: Vec::new(),
        });
        if let Some(p) = parent {
            nodes[p].children.push(idx);
        } else {
            roots.push(idx);
        }
        stack.push(idx);
    }
    // Allocate IDs for the root and every node.
    objects.push(Vec::new());
    let root_id = objects.len() as u32;
    let node_ids: Vec<u32> = nodes
        .iter()
        .map(|_| {
            objects.push(Vec::new());
            objects.len() as u32
        })
        .collect();
    let descendant_count = |nodes: &[Node], idx: usize| -> usize {
        let mut total = 0usize;
        let mut todo: Vec<usize> = nodes[idx].children.clone();
        while let Some(c) = todo.pop() {
            total += 1;
            todo.extend_from_slice(&nodes[c].children);
        }
        total
    };
    let total_entries = nodes.len();
    for idx in 0..nodes.len() {
        let node = &nodes[idx];
        let parent_id = node.parent.map(|p| node_ids[p]).unwrap_or(root_id);
        let mut dict = format!(
            "<< /Title {} /Parent {} 0 R",
            pdf_text_string(&node.title),
            parent_id
        );
        if let Some(first) = node.children.first() {
            write!(dict, " /First {} 0 R", node_ids[*first]).unwrap();
        }
        if let Some(last) = node.children.last() {
            write!(dict, " /Last {} 0 R", node_ids[*last]).unwrap();
        }
        if !node.children.is_empty() {
            write!(dict, " /Count {}", descendant_count(&nodes, idx)).unwrap();
        }
        let siblings: &Vec<usize> = match node.parent {
            Some(p) => &nodes[p].children,
            None => &roots,
        };
        if let Some(pos) = siblings.iter().position(|s| *s == idx) {
            if pos > 0 {
                write!(dict, " /Prev {} 0 R", node_ids[siblings[pos - 1]]).unwrap();
            }
            if pos + 1 < siblings.len() {
                write!(dict, " /Next {} 0 R", node_ids[siblings[pos + 1]]).unwrap();
            }
        } else {
            let pos = roots.iter().position(|s| *s == idx);
            if let Some(pos) = pos {
                if pos > 0 {
                    write!(dict, " /Prev {} 0 R", node_ids[roots[pos - 1]]).unwrap();
                }
                if pos + 1 < roots.len() {
                    write!(dict, " /Next {} 0 R", node_ids[roots[pos + 1]]).unwrap();
                }
            }
        }
        // Parent siblings are already handled above (nodes with a parent use
        // the parent's children list as their sibling list).
        write!(dict, " /Dest [{} 0 R /Fit] >>", node.page_id).unwrap();
        objects[(node_ids[idx] - 1) as usize] = dict.into_bytes();
    }
    let mut root = String::from("<< /Type /Outlines");
    if let Some(first) = roots.first() {
        write!(root, " /First {} 0 R", node_ids[*first]).unwrap();
    }
    if let Some(last) = roots.last() {
        write!(root, " /Last {} 0 R", node_ids[*last]).unwrap();
    }
    write!(root, " /Count {} >>", total_entries).unwrap();
    objects[(root_id - 1) as usize] = root.into_bytes();
    root_id
}

fn fmt_num(v: f32) -> String {
    if (v.fract()).abs() < 1e-4 {
        format!("{}", v.round() as i64)
    } else {
        format!("{:.3}", v)
    }
}

fn rgb_str(c: [f32; 3]) -> String {
    format!("{} {} {}", fmt_num(c[0]), fmt_num(c[1]), fmt_num(c[2]))
}

fn emit_op(
    op: &Op,
    page_height: f32,
    encoders: &BTreeMap<Font, FontEncoding>,
    used_fonts: &mut BTreeSet<Font>,
    used_images: &mut BTreeSet<usize>,
    out: &mut String,
) {
    match op {
        Op::Text { x, baseline_y, size, runs } => {
            let pdf_y = page_height - baseline_y;
            write!(out, "BT 1 0 0 1 {} {} Tm\n", fmt_num(*x), fmt_num(pdf_y)).unwrap();
            for (font, text) in runs {
                used_fonts.insert(*font);
                let enc = encoders.get(font).expect("font encoding");
                let bytes = enc.encode(text);
                write!(
                    out,
                    "/{} {} Tf <{}> Tj\n",
                    font.resource(),
                    fmt_num(*size),
                    hex_bytes(&bytes)
                )
                .unwrap();
            }
            out.push_str("ET\n");
        }
        Op::FillRect { x, y, w, h, color } => {
            let pdf_y = page_height - y - h;
            write!(
                out,
                "{} rg {} {} {} {} re f\n",
                rgb_str(*color),
                fmt_num(*x),
                fmt_num(pdf_y),
                fmt_num(*w),
                fmt_num(*h)
            )
            .unwrap();
        }
        Op::StrokeRect { x, y, w, h, width, color } => {
            let pdf_y = page_height - y - h;
            write!(
                out,
                "{} RG {} w {} {} {} {} re S\n",
                rgb_str(*color),
                fmt_num(*width),
                fmt_num(*x),
                fmt_num(pdf_y),
                fmt_num(*w),
                fmt_num(*h)
            )
            .unwrap();
        }
        Op::Line { x1, y1, x2, y2, width, color } => {
            write!(
                out,
                "{} RG {} w {} {} m {} {} l S\n",
                rgb_str(*color),
                fmt_num(*width),
                fmt_num(*x1),
                fmt_num(page_height - y1),
                fmt_num(*x2),
                fmt_num(page_height - y2)
            )
            .unwrap();
        }
        Op::Polyline { points, closed, width, color } => {
            if points.is_empty() {
                return;
            }
            write!(out, "{} RG {} w ", rgb_str(*color), fmt_num(*width)).unwrap();
            for (i, (x, y)) in points.iter().enumerate() {
                let cmd = if i == 0 { "m" } else { "l" };
                write!(out, "{} {} {} ", cmd, fmt_num(*x), fmt_num(page_height - y)).unwrap();
            }
            out.push_str(if *closed { "h S\n" } else { "S\n" });
        }
        Op::Bezier { start, c1, c2, end, width, color } => {
            write!(
                out,
                "{} RG {} w {} {} m {} {} {} {} {} {} c S\n",
                rgb_str(*color),
                fmt_num(*width),
                fmt_num(start.0),
                fmt_num(page_height - start.1),
                fmt_num(c1.0),
                fmt_num(page_height - c1.1),
                fmt_num(c2.0),
                fmt_num(page_height - c2.1),
                fmt_num(end.0),
                fmt_num(page_height - end.1)
            )
            .unwrap();
        }
        Op::Circle { cx, cy, r, width, color } => {
            let cx = *cx;
            let cy = *cy;
            let r = *r;
            let width = *width;
            let color = *color;
            let k = 0.5522848 * r;
            let p = |dx: f32, dy: f32| (cx + dx, page_height - (cy + dy));
            write!(out, "{} RG {} w ", rgb_str(color), fmt_num(width)).unwrap();
            let start = p(r, 0.0);
            write!(out, "{} {} m\n", fmt_num(start.0), fmt_num(start.1)).unwrap();
            let curves = [
                (p(r, k), p(k, r), p(0.0, r)),
                (p(-k, r), p(-r, k), p(-r, 0.0)),
                (p(-r, -k), p(-k, -r), p(0.0, -r)),
                (p(k, -r), p(r, -k), p(r, 0.0)),
            ];
            for (c1, c2, end) in curves {
                write!(
                    out,
                    "{} {} {} {} {} {} c\n",
                    fmt_num(c1.0),
                    fmt_num(c1.1),
                    fmt_num(c2.0),
                    fmt_num(c2.1),
                    fmt_num(end.0),
                    fmt_num(end.1)
                )
                .unwrap();
            }
            out.push_str("h S\n");
        }
        Op::Image { image, x, y, w, h } => {
            used_images.insert(image.0);
            let pdf_y = page_height - y - h;
            write!(
                out,
                "q {} 0 0 {} {} {} cm /Im{} Do Q\n",
                fmt_num(*w),
                fmt_num(*h),
                fmt_num(*x),
                fmt_num(pdf_y),
                image.0
            )
            .unwrap();
        }
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(s, "{:02X}", b).unwrap();
    }
    s
}

fn pdf_text_string(s: &str) -> String {
    if s.chars().all(|c| c.is_ascii() && !c.is_ascii_control()) {
        let mut out = String::from("(");
        for ch in s.chars() {
            match ch {
                '(' | ')' | '\\' => {
                    out.push('\\');
                    out.push(ch);
                }
                _ => out.push(ch),
            }
        }
        out.push(')');
        out
    } else {
        let mut bytes: Vec<u8> = vec![0xFE, 0xFF];
        for unit in s.encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        format!("<{}>", hex_bytes(&bytes))
    }
}

// ---------------------------------------------------------------------------
// Text encodings
// ---------------------------------------------------------------------------

struct FontEncoding {
    is_symbol: bool,
    char_to_code: BTreeMap<char, u8>,
    code_to_char: BTreeMap<u8, char>,
}

impl FontEncoding {
    fn build(font: Font, chars: &BTreeSet<char>) -> Self {
        if font.is_symbol() {
            let mut char_to_code = BTreeMap::new();
            for &ch in chars {
                if let Some(code) = symbol_code(ch) {
                    char_to_code.insert(ch, code);
                }
            }
            return FontEncoding {
                is_symbol: true,
                char_to_code,
                code_to_char: BTreeMap::new(),
            };
        }
        let mut char_to_code: BTreeMap<char, u8> = BTreeMap::new();
        let mut code_to_char: BTreeMap<u8, char> = BTreeMap::new();
        // First reserve the native WinAnsi codes for every character that has
        // one; this keeps widths/rendering sane for punctuation and Latin-1.
        for &ch in chars {
            if let Some(code) = winansi_code(ch) {
                char_to_code.insert(ch, code);
                code_to_char.insert(code, ch);
            }
        }
        // Assign unused code points for other Unicode characters.
        let undefined = [0x81u8, 0x8du8, 0x8fu8, 0x90u8, 0x9du8];
        for &ch in chars {
            if char_to_code.contains_key(&ch) {
                continue;
            }
            let mut assigned = None;
            for code in 0x20u8..=0xFFu8 {
                if code < 0x80 && !(0x20..=0x7E).contains(&code) {
                    continue;
                }
                if undefined.contains(&code) {
                    continue;
                }
                if code_to_char.contains_key(&code) {
                    continue;
                }
                assigned = Some(code);
                break;
            }
            let code = assigned.unwrap_or_else(|| {
                panic!("test PDF font {:?} ran out of byte codes for Unicode chars", font)
            });
            char_to_code.insert(ch, code);
            code_to_char.insert(code, ch);
        }
        FontEncoding { is_symbol: false, char_to_code, code_to_char }
    }

    fn encode(&self, text: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len());
        for ch in text.chars() {
            let ch = if ch == '\n' || ch == '\r' || ch == '\t' { ' ' } else { ch };
            if self.is_symbol {
                let code = symbol_code(ch).unwrap_or(0x3F);
                out.push(code);
            } else {
                let code = self.char_to_code.get(&ch).copied().unwrap_or_else(|| {
                    // Fallback for characters not collected (shouldn't happen).
                    if (ch as u32) < 0x80 {
                        ch as u8
                    } else {
                        b'?'
                    }
                });
                out.push(code);
            }
        }
        out
    }
}

fn winansi_code(ch: char) -> Option<u8> {
    let cp = ch as u32;
    if (0x20..=0x7E).contains(&cp) {
        return Some(cp as u8);
    }
    if (0xA0..=0xFF).contains(&cp) {
        return Some(cp as u8);
    }
    let code = match cp {
        0x20AC => 0x80,
        0x201A => 0x82,
        0x0192 => 0x83,
        0x201E => 0x84,
        0x2026 => 0x85,
        0x2020 => 0x86,
        0x2021 => 0x87,
        0x02C6 => 0x88,
        0x2030 => 0x89,
        0x0160 => 0x8A,
        0x2039 => 0x8B,
        0x0152 => 0x8C,
        0x017D => 0x8E,
        0x2018 => 0x91,
        0x2019 => 0x92,
        0x201C => 0x93,
        0x201D => 0x94,
        0x2022 => 0x95,
        0x2013 => 0x96,
        0x2014 => 0x97,
        0x02DC => 0x98,
        0x2122 => 0x99,
        0x0161 => 0x9A,
        0x203A => 0x9B,
        0x0153 => 0x9C,
        0x017E => 0x9E,
        0x0178 => 0x9F,
        _ => return None,
    };
    Some(code)
}

fn symbol_code(ch: char) -> Option<u8> {
    // Keep digits/operators/space as ASCII, map letters to Greek and common
    // mathematical symbols according to the Adobe Symbol encoding.
    let cp = ch as u32;
    if ch == ' ' || (0x2A..=0x3F).contains(&cp) || (0x30..=0x39).contains(&cp) {
        return Some(cp as u8);
    }
    let code = match ch {
        // Greek uppercase.
        'Α' => 0x41, 'Β' => 0x42, 'Χ' => 0x43, 'Δ' => 0x44, 'Ε' => 0x45,
        'Φ' => 0x46, 'Γ' => 0x47, 'Η' => 0x48, 'Ι' => 0x49, 'ϑ' => 0x4A,
        'Κ' => 0x4B, 'Λ' => 0x4C, 'Μ' => 0x4D, 'Ν' => 0x4E, 'Ο' => 0x4F,
        'Π' => 0x50, 'Θ' => 0x51, 'Ρ' => 0x52, 'Σ' => 0x53, 'Τ' => 0x54,
        'Υ' => 0x55, 'ς' => 0x56, 'Ω' => 0x57, 'Ξ' => 0x58, 'Ψ' => 0x59,
        'Ζ' => 0x5A,
        // Greek lowercase.
        'α' => 0x61, 'β' => 0x62, 'χ' => 0x63, 'δ' => 0x64, 'ε' => 0x65,
        'φ' => 0x66, 'γ' => 0x67, 'η' => 0x68, 'ι' => 0x69, 'ϕ' => 0x6A,
        'κ' => 0x6B, 'λ' => 0x6C, 'μ' => 0x6D, 'ν' => 0x6E, 'ο' => 0x6F,
        'π' => 0x70, 'θ' => 0x71, 'ρ' => 0x72, 'σ' => 0x73, 'τ' => 0x74,
        'υ' => 0x75, 'ϖ' => 0x76, 'ω' => 0x77, 'ξ' => 0x78, 'ψ' => 0x79,
        'ζ' => 0x7A,
        // Operators and relations.
        '≤' => 0xA3, '∞' => 0xA5, '↔' => 0xAB, '←' => 0xAC, '↑' => 0xAD,
        '→' => 0xAE, '↓' => 0xAF, '°' => 0xB0, '±' => 0xB1, '≥' => 0xB3,
        '×' => 0xB4, '∝' => 0xB5, '∂' => 0xB6, '•' => 0xB7, '÷' => 0xB8,
        '≠' => 0xB9, '≡' => 0xBA, '≈' => 0xBB, '…' => 0xBC, '′' => 0xA2,
        '″' => 0xB2, '∅' => 0xC6, '∩' => 0xC7, '∪' => 0xC8, '⊃' => 0xC9,
        '⊇' => 0xCA, '⊄' => 0xCB, '⊂' => 0xCC, '⊆' => 0xCD, '∈' => 0xCE,
        '∉' => 0xCF, '∠' => 0xD0, '∇' => 0xD1, '∏' => 0xD5, '√' => 0xD6,
        '⋅' => 0xD7, '¬' => 0xD8, '∧' => 0xD9, '∨' => 0xDA, '⇔' => 0xDB,
        '⇐' => 0xDC, '⇑' => 0xDD, '⇒' => 0xDE, '⇓' => 0xDF, '◊' => 0xE0,
        '∑' => 0xE5, '∫' => 0xF2, '∮' => 0xF2,
        '=' => 0x3D, '+' => 0x2B, '-' => 0x2D, '(' => 0x28, ')' => 0x29,
        '[' => 0x5B, ']' => 0x5D, '{' => 0x7B, '}' => 0x7D, ',' => 0x2C,
        '.' => 0x2E, '/' => 0x2F, ':' => 0x3A, ';' => 0x3B,
        _ => return None,
    };
    Some(code)
}

fn build_tounicode_cmap(code_to_char: &BTreeMap<u8, char>) -> Vec<u8> {
    let mut s = String::new();
    s.push_str("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n");
    s.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n");
    s.push_str("/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n");
    s.push_str("1 begincodespacerange\n<00> <FF>\nendcodespacerange\n");
    let entries: Vec<(u8, char)> = code_to_char.iter().map(|(c, ch)| (*c, *ch)).collect();
    for chunk in entries.chunks(100) {
        write!(s, "{} beginbfchar\n", chunk.len()).unwrap();
        for (code, ch) in chunk {
            let mut buf = [0u16; 2];
            let units = ch.encode_utf16(&mut buf);
            let mut hex = String::new();
            for unit in units {
                write!(hex, "{:04X}", unit).unwrap();
            }
            write!(s, "<{:02X}> <{}>\n", code, hex).unwrap();
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s.into_bytes()
}

// ---------------------------------------------------------------------------
// Stored zlib stream (for /FlateDecode image data)
// ---------------------------------------------------------------------------

fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78u8, 0x01];
    if data.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
    } else {
        let mut i = 0usize;
        while i < data.len() {
            let chunk = (data.len() - i).min(65535);
            let last = i + chunk == data.len();
            out.push(if last { 0x01 } else { 0x00 });
            let len = chunk as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(&data[i..i + chunk]);
            i += chunk;
        }
    }
    let checksum = adler32(data);
    out.extend_from_slice(&checksum.to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}
