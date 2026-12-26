mod support;

use serde_json::Value;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use support::harness::{bin, read_markdown, TempDir};
use support::pdf::{Font, OutlineEntry, PdfBuilder};
use support::validate::validate_outputs;

const RECOVERED_HEADING: &str = "# Recovered Heading";
const RECOVERED_PARAGRAPH: &str = "Recovered paragraph text.";
const VISION_HEADING: &str = "Vision Heading";
const VISION_PARAGRAPH: &str = "Vision paragraph text.";

fn sample_script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join("ai-command")
        .join(name)
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn write_executable(dir: &Path, name: &str, contents: &str) -> PathBuf {
    fs::create_dir_all(dir).expect("create bin dir");
    let path = dir.join(name);
    fs::write(&path, contents).expect("write script");
    let mut perms = fs::metadata(&path).expect("script metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("chmod script");
    path
}

fn clean_text_page(pdf: &mut PdfBuilder, label: &str) {
    pdf.add_page(612.0, 792.0, |p| {
        p.text(
            50.0,
            100.0,
            12.0,
            Font::Helvetica,
            format!("{} has a full text layer with plenty of ordinary words for extraction.", label),
        );
        p.text(
            50.0,
            120.0,
            12.0,
            Font::Helvetica,
            format!("{} continues on a second line so automatic fallback stays inactive.", label),
        );
    });
}

fn short_placeholder_page(pdf: &mut PdfBuilder) {
    pdf.add_page(612.0, 792.0, |p| {
        p.text(50.0, 100.0, 12.0, Font::Helvetica, "Placeholder page text");
        p.fill_rect(120.0, 140.0, 340.0, 260.0, [0.92, 0.94, 1.0]);
        p.stroke_rect(120.0, 140.0, 340.0, 260.0, 2.0, [0.1, 0.1, 0.4]);
        p.circle(290.0, 270.0, 55.0, 2.0, [0.7, 0.1, 0.1]);
    });
}

fn textless_vector_page(pdf: &mut PdfBuilder) {
    pdf.add_page(612.0, 792.0, |p| {
        p.fill_rect(120.0, 140.0, 340.0, 260.0, [0.92, 0.94, 1.0]);
        p.stroke_rect(120.0, 140.0, 340.0, 260.0, 2.0, [0.1, 0.1, 0.4]);
        p.circle(290.0, 270.0, 55.0, 2.0, [0.7, 0.1, 0.1]);
        p.line(150.0, 350.0, 430.0, 200.0, 1.5, [0.1, 0.4, 0.1]);
    });
}

fn run_converter_with_env(
    lib: &Path,
    input: &Path,
    out: &Path,
    extra: &[&str],
    envs: &[(&str, &str)],
    removed_envs: &[&str],
) -> Output {
    let mut command = Command::new(bin());
    command.arg(input).arg(out).arg("--pdfium-lib").arg(lib);
    for arg in extra {
        command.arg(arg);
    }
    for name in removed_envs {
        command.env_remove(name);
    }
    for (name, value) in envs {
        command.env(name, value);
    }
    command.output().expect("run pdf2epub-rs binary")
}

fn expect_success_report(output: &Output, out: &Path) -> Value {
    assert!(
        output.status.success(),
        "pdf2epub-rs failed\nstdout={}\nstderr={}",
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

fn warnings_text(report: &Value) -> String {
    report["warnings"]
        .as_array()
        .expect("warnings array")
        .iter()
        .filter_map(|w| w.as_str())
        .collect::<Vec<_>>()
        .join(" | ")
}

fn write_fake_tesseract(dir: &Path) -> PathBuf {
    let script = r#"#!/usr/bin/env bash
set -euo pipefail
image="${1:-}"
mode="${2:-}"
if [ -z "$image" ] || [ ! -f "$image" ]; then
    echo "fake tesseract: missing or non-file image argument: '$image'" >&2
    exit 3
fi
if [ "$mode" != "stdout" ]; then
    echo "fake tesseract: expected output base 'stdout', got '$mode'" >&2
    exit 4
fi
shift 2
seen_lang=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        -l)
            if [ "$#" -lt 2 ] || [ -z "${2:-}" ]; then
                echo "fake tesseract: -l requires a non-empty language" >&2
                exit 5
            fi
            if [ "$2" != "${TESSERACT_LANG:-}" ]; then
                echo "fake tesseract: unexpected language '$2', expected '${TESSERACT_LANG:-}'" >&2
                exit 6
            fi
            seen_lang=1
            shift 2
            ;;
        *)
            echo "fake tesseract: unexpected argument '$1'" >&2
            exit 7
            ;;
    esac
done
if [ -n "${TESSERACT_LANG:-}" ] && [ -z "$seen_lang" ]; then
    echo "fake tesseract: TESSERACT_LANG was set but -l was not passed" >&2
    exit 8
fi
if [ -z "${TESSERACT_LANG:-}" ] && [ -n "$seen_lang" ]; then
    echo "fake tesseract: -l was passed with TESSERACT_LANG unset" >&2
    exit 9
fi
printf '# Recovered Heading\n\nRecovered paragraph text.\n'
"#;
    write_executable(dir, "tesseract", script)
}

#[test]
fn test_tesseract_sample_runs_through_cli_and_replaces_thin_page() {
    let lib = pdfium_or_skip!();
    let script = sample_script("tesseract-ocr.sh");
    assert!(script.is_file(), "missing sample script {}", script.display());

    let mut pdf = PdfBuilder::new();
    clean_text_page(&mut pdf, "Clean page");
    short_placeholder_page(&mut pdf);
    pdf.set_outline(vec![OutlineEntry::new(1, "Recovered Chapter", 1)]);

    let tmp = TempDir::new("ai_sample_tesseract_ok");
    let fake_bin = tmp.join("fake-bin");
    write_fake_tesseract(&fake_bin);
    let input = tmp.write("sample_tesseract_ok.pdf", &pdf.finish());
    let out = tmp.join("out");

    let path_env = format!(
        "{}:{}",
        fake_bin.display(),
        env::var("PATH").unwrap_or_default()
    );
    let cmd = format!("\"{}\" {{image}} {{out}} {{page}}", script.display());
    let output = run_converter_with_env(
        &lib,
        &input,
        &out,
        &["--ai-fallback", "auto", "--ai-command", &cmd],
        &[("PATH", &path_env), ("TESSERACT_LANG", "eng")],
        &[],
    );
    let report = expect_success_report(&output, &out);

    assert_eq!(report["ai_fallback"]["mode"], "auto");
    assert_eq!(report["ai_fallback"]["command"], cmd);
    assert_eq!(report["warnings"].as_array().unwrap().len(), 0, "warnings={}", warnings_text(&report));
    assert_eq!(report["images"], 0, "AI output should replace the placeholder page image");
    let md = read_markdown(&out, &input);
    assert!(md.contains(RECOVERED_HEADING), "missing recovered heading:\n{}", md);
    assert!(md.contains(RECOVERED_PARAGRAPH), "missing recovered paragraph:\n{}", md);
    assert!(!md.contains("Placeholder page text"), "thin placeholder text should be replaced:\n{}", md);
    assert!(md.contains("Clean page has a full text layer"), "clean page text should remain:\n{}", md);

    let summary = validate_outputs(&out, &input, false);
    assert!(summary.all_xhtml().contains("<h1>Recovered Heading</h1>"), "xhtml:\n{}", summary.all_xhtml());
    assert!(summary.all_xhtml().contains(RECOVERED_PARAGRAPH));
}

#[test]
fn test_tesseract_sample_without_tesseract_warns_and_falls_back_to_page_image() {
    let lib = pdfium_or_skip!();
    let script = sample_script("tesseract-ocr.sh");
    let sh = find_on_path("sh").expect("sh on PATH for fallback test");
    let bash = find_on_path("bash").expect("bash on PATH for fallback test");

    let mut pdf = PdfBuilder::new();
    clean_text_page(&mut pdf, "Healthy page");
    textless_vector_page(&mut pdf);
    pdf.set_outline(vec![OutlineEntry::new(1, "Missing Tesseract Chapter", 1)]);

    let tmp = TempDir::new("ai_sample_tesseract_missing");
    let minimal_bin = tmp.join("minimal-bin");
    fs::create_dir_all(&minimal_bin).expect("create minimal bin dir");
    std::os::unix::fs::symlink(&sh, minimal_bin.join("sh")).expect("symlink sh");
    std::os::unix::fs::symlink(&bash, minimal_bin.join("bash")).expect("symlink bash");
    assert!(!minimal_bin.join("tesseract").exists());

    let input = tmp.write("sample_tesseract_missing.pdf", &pdf.finish());
    let out = tmp.join("out");
    let cmd = format!("\"{}\" {{image}} {{out}} {{page}}", script.display());
    let path_env = minimal_bin.display().to_string();
    let output = run_converter_with_env(
        &lib,
        &input,
        &out,
        &["--ai-fallback", "auto", "--ai-command", &cmd],
        &[("PATH", &path_env)],
        &["TESSERACT_LANG"],
    );
    let report = expect_success_report(&output, &out);

    let warnings = warnings_text(&report);
    assert!(!warnings.is_empty(), "missing tesseract should record a warning");
    assert!(
        warnings.to_lowercase().contains("tesseract not found"),
        "warning should explain that tesseract is missing: {}",
        warnings
    );
    assert!(warnings.contains("page 2"), "warning should identify the fallback page: {}", warnings);
    assert_eq!(report["images"], 1, "failed OCR should fall back to a deterministic page image");
    let md = read_markdown(&out, &input);
    assert!(md.contains("Healthy page has a full text layer"), "clean page text missing:\n{}", md);
    assert!(md.contains("p002-page"), "fallback page image missing:\n{}", md);

    let summary = validate_outputs(&out, &input, false);
    assert!(summary.all_xhtml().contains("<img"), "fallback section should not be empty");
}

struct RecordedRequest {
    head: String,
    body: Vec<u8>,
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

fn read_http_request(stream: &mut TcpStream) -> Option<RecordedRequest> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        if let Some(pos) = find_bytes(&data, b"\r\n\r\n") {
            break pos + 4;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => data.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
    };
    let head = String::from_utf8_lossy(&data[..header_end]).to_string();
    let content_length = head
        .lines()
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .next()
        .unwrap_or(0);
    let total = header_end + content_length;
    while data.len() < total {
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => data.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
    }
    Some(RecordedRequest {
        head,
        body: data[header_end..total].to_vec(),
    })
}

fn start_vision_server(
    response_json: &str,
) -> (
    String,
    mpsc::Receiver<RecordedRequest>,
    thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test HTTP server");
    let addr = listener.local_addr().expect("test server local addr");
    listener.set_nonblocking(true).expect("set listener nonblocking");
    let (tx, rx) = mpsc::channel();
    let response_body = response_json.to_string();
    let handle = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(8);
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break Some(stream),
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        break None;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break None,
            }
        };
        let Some(mut stream) = stream else {
            return;
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let Some(request) = read_http_request(&mut stream) else {
            return;
        };
        let _ = tx.send(request);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            response_body.len(),
            response_body
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    });
    (format!("http://127.0.0.1:{}/v1", addr.port()), rx, handle)
}

#[test]
fn test_ai_vision_sample_sends_request_and_writes_output_through_cli() {
    let lib = pdfium_or_skip!();
    if find_on_path("python3").is_none() {
        eprintln!("SKIP ai_command_samples: python3 not found on PATH");
        return;
    }
    let script = sample_script("ai-vision.py");
    assert!(script.is_file(), "missing sample script {}", script.display());

    let response = "{\"choices\":[{\"message\":{\"content\":\"# Vision Heading\\n\\nVision paragraph text.\"}}]}";
    let (base_url, recorded_rx, server) = start_vision_server(response);

    let mut pdf = PdfBuilder::new();
    textless_vector_page(&mut pdf);
    pdf.set_outline(vec![OutlineEntry::new(1, "Vision Chapter", 1)]);
    let tmp = TempDir::new("ai_sample_vision_ok");
    let input = tmp.write("sample_vision_ok.pdf", &pdf.finish());
    let out = tmp.join("out");
    let cmd = format!(
        "python3 \"{}\" --image {{image}} --out {{out}} --page {{page}}",
        script.display()
    );
    let output = run_converter_with_env(
        &lib,
        &input,
        &out,
        &["--ai-fallback", "always", "--ai-command", &cmd],
        &[
            ("AI_BASE_URL", base_url.as_str()),
            ("AI_API_KEY", "test-key"),
            ("AI_MODEL", "test-model"),
        ],
        &["AI_API_URL"],
    );
    let report = expect_success_report(&output, &out);
    server.join().expect("join test HTTP server");

    let recorded = recorded_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("test HTTP server should have recorded one POST request");
    let head_lower = recorded.head.to_ascii_lowercase();
    assert!(
        recorded.head.starts_with("POST /v1/chat/completions HTTP/1."),
        "unexpected request line:\n{}",
        recorded.head
    );
    assert!(head_lower.contains("authorization: bearer test-key"), "head:\n{}", recorded.head);
    assert!(head_lower.contains("content-type: application/json"), "head:\n{}", recorded.head);

    let body: Value = serde_json::from_slice(&recorded.body).expect("request body should be JSON");
    assert_eq!(body["model"], "test-model");
    assert_eq!(body["temperature"], 0);
    let messages = body["messages"].as_array().expect("messages array");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["role"], "user");
    let parts = messages[0]["content"].as_array().expect("content parts array");
    let text_part = parts
        .iter()
        .find(|part| part["type"] == "text")
        .expect("text prompt part");
    let prompt = text_part["text"].as_str().expect("text prompt");
    assert!(prompt.to_lowercase().contains("markdown"), "prompt:\n{}", prompt);
    assert!(prompt.contains("page 1"), "prompt should include page hint:\n{}", prompt);
    let image_part = parts
        .iter()
        .find(|part| part["type"] == "image_url")
        .expect("image_url part");
    let image_url = image_part["image_url"]["url"].as_str().expect("image url string");
    assert!(
        image_url.starts_with("data:image/png;base64,iVBORw0KGgo"),
        "expected PNG data URI, got prefix {:?}",
        image_url.chars().take(60).collect::<String>()
    );
    assert!(image_url.len() > 1000, "image payload unexpectedly small ({} chars)", image_url.len());

    assert_eq!(report["ai_fallback"]["mode"], "always");
    assert_eq!(report["warnings"].as_array().unwrap().len(), 0, "warnings={}", warnings_text(&report));
    let md = read_markdown(&out, &input);
    assert!(md.contains("# Vision Heading"), "missing vision heading:\n{}", md);
    assert!(md.contains(VISION_PARAGRAPH), "missing vision paragraph:\n{}", md);
    let summary = validate_outputs(&out, &input, false);
    assert!(
        summary.all_xhtml().contains(&format!("<h1>{}</h1>", VISION_HEADING)),
        "xhtml:\n{}",
        summary.all_xhtml()
    );
    assert!(summary.all_xhtml().contains(VISION_PARAGRAPH));
}

#[test]
fn test_ai_vision_sample_requires_api_key_and_supports_help() {
    if find_on_path("python3").is_none() {
        eprintln!("SKIP ai_command_samples: python3 not found on PATH");
        return;
    }
    let script = sample_script("ai-vision.py");
    let tmp = TempDir::new("ai_sample_vision_env");
    let out = tmp.join("vision.md");

    let missing_key = Command::new("python3")
        .arg(&script)
        .arg("--image")
        .arg(tmp.join("missing.png"))
        .arg("--out")
        .arg(&out)
        .env_remove("AI_API_KEY")
        .env_remove("AI_API_URL")
        .output()
        .expect("run ai-vision.py without AI_API_KEY");
    assert!(!missing_key.status.success(), "missing key should exit non-zero");
    let stderr = String::from_utf8_lossy(&missing_key.stderr).to_lowercase();
    assert!(
        stderr.contains("ai_api_key"),
        "stderr should mention the missing key: {}",
        String::from_utf8_lossy(&missing_key.stderr)
    );
    assert!(!out.exists(), "failed run must not create output");

    let help = Command::new("python3")
        .arg(&script)
        .arg("--help")
        .output()
        .expect("run ai-vision.py --help");
    assert!(help.status.success(), "help should exit 0");
    let help_stdout = String::from_utf8_lossy(&help.stdout);
    assert!(help_stdout.contains("--image"), "help missing --image:\n{}", help_stdout);
    assert!(help_stdout.contains("--out"), "help missing --out:\n{}", help_stdout);
    assert!(help_stdout.contains("--page"), "help missing --page:\n{}", help_stdout);
    assert!(help_stdout.contains("IMAGE") && help_stdout.contains("OUT"), "help missing positionals:\n{}", help_stdout);
    assert!(help_stdout.contains("AI_API_KEY"), "help missing env documentation:\n{}", help_stdout);
}
