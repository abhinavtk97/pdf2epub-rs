// Shared data structures for the pdf2epub-rs converter.

use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Span {
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub mono: bool,
    pub math: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LineFlags {
    pub heading_skip: bool,
    pub blockquote: bool,
    pub scene: bool,
    pub force_new: bool,
    pub force_cont: bool,
    pub drop_cont: bool,
    pub header_footer: bool,
    pub caption: bool,
    pub list_item: bool,
    pub heading: bool,
    pub table_cell: bool,
    pub footnote: bool,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub page: usize,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub baseline: f32,
    pub spans: Vec<Span>,
    pub text: String,
    pub size: f32,
    pub max_size: f32,
    pub bold_start: bool,
    pub mono: bool,
    pub math: bool,
    pub flags: LineFlags,
}

#[derive(Clone, Debug)]
pub struct ImageRef {
    pub filename: String,
    pub page: usize,
    pub bbox: (f32, f32, f32, f32),
    pub alt: String,
    pub caption: String,
    pub is_vector: bool,
    pub is_formula: bool,
}

#[derive(Clone, Debug)]
pub struct Bbox {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Bbox {
    pub fn width(&self) -> f32 { self.x1 - self.x0 }
    pub fn height(&self) -> f32 { self.y1 - self.y0 }
    pub fn cx(&self) -> f32 { (self.x0 + self.x1) * 0.5 }
    pub fn cy(&self) -> f32 { (self.y0 + self.y1) * 0.5 }
    pub fn area(&self) -> f32 { self.width().max(0.0) * self.height().max(0.0) }
    pub fn overlaps(&self, other: &Bbox, pad: f32) -> bool {
        self.x0 < other.x1 + pad && self.x1 > other.x0 - pad
            && self.y0 < other.y1 + pad && self.y1 > other.y0 - pad
    }
    pub fn union(&self, other: &Bbox) -> Bbox {
        Bbox {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TableBlock {
    pub page: usize,
    pub bbox: Bbox,
    pub rows: Vec<Vec<String>>,
    pub has_header: bool,
    pub caption: String,
}

#[derive(Clone, Debug)]
pub struct PageData {
    pub index: usize,
    pub width: f32,
    pub height: f32,
    pub lines: Vec<Line>,
    pub images: Vec<ImageRef>,
    pub tables: Vec<TableBlock>,
    pub paths: Vec<Bbox>,
    pub gutters: Vec<(f32, f32)>,
    pub spanning_ys: Vec<f32>,
    pub col_margins: Vec<f32>,
    pub num_cols: usize,
    pub median_advance: f32,
    pub ai_items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub struct ImageEntry {
    pub filename: String,
    pub data: Vec<u8>,
    pub ext: String,
    pub media_type: String,
    pub sha: String,
}

#[derive(Default)]
pub struct ImageRegistry {
    pub entries: Vec<ImageEntry>,
    pub by_hash: HashMap<String, String>,
    pub cover_filename: Option<String>,
    pub placements: usize,
}

#[derive(Clone, Debug)]
pub struct ListItem {
    pub runs: Vec<(String, bool)>,
    pub children: Vec<ListBlock>,
}

#[derive(Clone, Debug)]
pub struct ListBlock {
    pub ordered: bool,
    pub items: Vec<ListItem>,
}

#[derive(Clone, Debug)]
pub enum Item {
    Heading { level: u8, text: String },
    Paragraph { runs: Vec<(String, bool)> },
    Blockquote { lines: Vec<Vec<(String, bool)>> },
    SceneBreak,
    Image { filename: String, caption: String, alt: String },
    Table { rows: Vec<Vec<String>>, has_header: bool, caption: String },
    List(ListBlock),
    Code { text: String },
    Formula { filename: String, text: String },
    Footnote { lines: Vec<Vec<(String, bool)>> },
}

#[derive(Clone, Debug)]
pub struct Section {
    pub title: String,
    pub depth: usize,
    pub start_page: usize, // 1-based inclusive effective
    pub end_page: usize,   // 1-based exclusive effective
    pub synthetic: bool,
    pub skipped: bool,
    pub skip_reason: String,
    pub filename: String,
    pub target_filename: String,
    pub items: Vec<Item>,
    pub children: Vec<Section>,
    pub body_size: f32,
    pub margin: f32,
    pub hanging: bool,
    pub hanging_kind: String,
    pub empty_range: bool,
    pub raw_start_page: usize,
    pub raw_end_page: usize,
}

impl Section {
    pub fn new(title: String, depth: usize, start: usize, end: usize) -> Self {
        Section {
            title,
            depth,
            start_page: start,
            end_page: end,
            synthetic: false,
            skipped: false,
            skip_reason: String::new(),
            filename: String::new(),
            target_filename: String::new(),
            items: Vec::new(),
            children: Vec::new(),
            body_size: 0.0,
            margin: 0.0,
            hanging: false,
            hanging_kind: String::new(),
            empty_range: end <= start,
            raw_start_page: start,
            raw_end_page: end,
        }
    }
}

#[derive(Clone, Debug)]
pub struct OutlineEntry {
    pub level: usize,
    pub title: String,
    pub page: usize, // 1-based
}

#[derive(Clone, Debug)]
pub struct DocInfo {
    pub title: String,
    pub author: String,
    pub modified: String,
    pub creation: String,
    pub page_count: usize,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub input_pdf: std::path::PathBuf,
    pub output_dir: std::path::PathBuf,
    pub title: Option<String>,
    pub author: Option<String>,
    pub language: String,
    pub markdown_only: bool,
    pub epub_only: bool,
    pub keep_contents: bool,
    pub max_pages: Option<usize>,
    pub start_page: Option<usize>,
    pub pdfium_lib: Option<String>,
    pub no_download: bool,
    pub ai_fallback: String, // never | auto | always
    pub ai_command: Option<String>,
    pub ai_backend: Option<String>,
    pub fallback_dpi: f32,
}
