//! Test harness helpers: temp directories, locating libpdfium, and running the
//! compiled `pdf2epub-rs` binary.

use serde_json::Value;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::ZipArchive;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(label: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "pdf2epub-rs-rs-test-{}-{}-{}",
            label,
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create temp parent dir");
        }
        fs::write(&p, bytes).expect("write temp file");
        p
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Locate the platform PDFium library the same way the CLI does, or return
/// None for a clear skip message in environments where it has not been fetched.
pub fn pdfium_lib() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("PDFIUM_PATH") {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let names: &[&str] = if cfg!(target_os = "windows") {
        &["pdfium.dll"]
    } else if cfg!(target_os = "macos") {
        &["libpdfium.dylib"]
    } else {
        &["libpdfium.so"]
    };
    for name in names {
        let candidates = [
            manifest.join("vendor/pdfium/lib").join(name),
            manifest.join("vendor/pdfium").join(name),
            manifest.join("../vendor/pdfium/lib").join(name),
        ];
        if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
            return Some(found);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in names {
                let beside = dir.join(name);
                if beside.is_file() {
                    return Some(beside);
                }
            }
        }
    }
    None
}

pub fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_pdf2epub-rs")
}

pub fn run_raw(cwd: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run pdf2epub-rs binary")
}

pub fn run_pdf(lib: &Path, pdf: &Path, out: &Path, extra: &[&str]) -> Output {
    let mut cmd = Command::new(bin());
    cmd.arg(pdf).arg(out);
    if !extra.iter().any(|a| *a == "--pdfium-lib") {
        cmd.arg("--pdfium-lib").arg(lib);
    }
    for a in extra {
        cmd.arg(a);
    }
    cmd.output().expect("run pdf2epub-rs binary")
}

/// Run the converter and require success; returns the parsed report JSON.
pub fn convert_ok(lib: &Path, pdf: &Path, out: &Path, extra: &[&str]) -> Value {
    let output = run_pdf(lib, pdf, out, extra);
    assert!(
        output.status.success(),
        "pdf2epub-rs failed for {} {:?}\nstdout={}\nstderr={}",
        pdf.display(),
        extra,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !String::from_utf8_lossy(&output.stdout).trim().is_empty(),
        "converter success should print a summary"
    );
    let report_text = fs::read_to_string(out.join("conversion-report.json"))
        .unwrap_or_else(|e| panic!("missing conversion-report.json: {}", e));
    serde_json::from_str(&report_text).expect("parse report JSON")
}

/// Run the converter expecting a clean non-zero failure.
pub fn convert_err(lib: &Path, pdf: &Path, out: &Path, extra: &[&str]) -> Output {
    let output = run_pdf(lib, pdf, out, extra);
    assert!(
        !output.status.success(),
        "expected pdf2epub-rs failure for {:?} {:?}, stdout={} stderr={}",
        pdf,
        extra,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.to_lowercase().contains("converted"),
        "failure must not print a misleading success summary: {}",
        stdout
    );
    output
}

pub fn slug_for(pdf: &Path) -> String {
    pdf.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document")
        .to_string()
}

pub fn output_paths(out: &Path, pdf: &Path) -> (PathBuf, PathBuf) {
    let slug = slug_for(pdf);
    (out.join(format!("{}.md", slug)), out.join(format!("{}.epub", slug)))
}

pub fn read_markdown(out: &Path, pdf: &Path) -> String {
    let (md, _) = output_paths(out, pdf);
    fs::read_to_string(&md)
        .unwrap_or_else(|e| panic!("read markdown {}: {}", md.display(), e))
}

pub fn read_zip_entry(archive: &mut ZipArchive<fs::File>, name: &str) -> Option<String> {
    let mut file = archive.by_name(name).ok()?;
    let mut s = String::new();
    file.read_to_string(&mut s).ok()?;
    Some(s)
}

pub fn read_zip_bytes(archive: &mut ZipArchive<fs::File>, name: &str) -> Option<Vec<u8>> {
    let mut file = archive.by_name(name).ok()?;
    let mut b = Vec::new();
    file.read_to_end(&mut b).ok()?;
    Some(b)
}

/// Open an EPUB and return its entry names and selected raw text.
pub struct OpenedEpub {
    pub names: Vec<String>,
    pub archive: ZipArchive<fs::File>,
}

impl OpenedEpub {
    pub fn open(path: &Path) -> Self {
        let file = fs::File::open(path).unwrap_or_else(|e| panic!("open {}: {}", path.display(), e));
        let mut archive = ZipArchive::new(file).expect("zip archive");
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().unwrap().to_string())
            .collect();
        OpenedEpub { names, archive }
    }

    pub fn text(&mut self, name: &str) -> String {
        read_zip_entry(&mut self.archive, name)
            .unwrap_or_else(|| panic!("missing zip entry {}", name))
    }

    pub fn bytes(&mut self, name: &str) -> Vec<u8> {
        read_zip_bytes(&mut self.archive, name)
            .unwrap_or_else(|| panic!("missing zip entry {}", name))
    }
}

/// Count non-overlapping occurrences of `needle` in `haystack`.
pub fn count_matches(haystack: &str, needle: &str) -> usize {
    haystack.match_indices(needle).count()
}

/// Extract the value of the first capture group for a simple regex-like manual
/// search; kept here so tests don't need extra regex setup for tiny checks.
pub fn line_index(text: &str, needle: &str) -> Option<usize> {
    text.find(needle)
}
