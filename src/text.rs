// Text normalization, escaping and utility helpers.

use crate::model::Span;
use std::sync::LazyLock;
use regex::Regex;

pub fn expand_ligature(c: char) -> &'static str {
    match c {
        '\u{fb00}' => "ff",
        '\u{fb01}' => "fi",
        '\u{fb02}' => "fl",
        '\u{fb03}' => "ffi",
        '\u{fb04}' => "ffl",
        '\u{fb05}' | '\u{fb06}' => "st",
        '\u{00ad}' => "",
        _ => "",
    }
}

/// Normalize NBSP/ligatures/zero-width and strip XML-illegal control chars.
pub fn normalize_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{00a0}' | '\u{202f}' | '\u{2009}' => out.push(' '),
            '\u{200b}' | '\u{feff}' => {}
            '\u{fb00}'..='\u{fb06}' | '\u{00ad}' => out.push_str(expand_ligature(ch)),
            '\t' | '\n' | '\r' => out.push(' '),
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {}
            c => out.push(c),
        }
    }
    out
}

pub fn collapse_ws(text: &str) -> String {
    let norm = normalize_text(text);
    let mut out = String::with_capacity(norm.len());
    let mut pending_space = false;
    let mut started = false;
    for ch in norm.chars() {
        if ch.is_whitespace() {
            if started {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
            started = true;
        }
    }
    join_hyphen_spaces(&out)
}

/// Join accidental inline spaces after a hyphenated word fragment, e.g.
/// `long- awaited` produced when a line break was reflowed into `long- awaited`.
/// Spaced dashes (`word - word`, `word — word`) are left untouched.
pub fn join_hyphen_spaces(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if matches!(ch, '-' | '\u{2010}') && i > 0 && chars[i - 1].is_alphanumeric() {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j > i + 1 && j < chars.len() && chars[j].is_alphabetic() {
                out.push(ch);
                i = j;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn join_hyphen_spaces_runs(runs: Vec<(String, bool)>) -> Vec<(String, bool)> {
    let mut flat: Vec<(char, bool)> = Vec::new();
    for (text, bold) in &runs {
        for ch in text.chars() {
            flat.push((ch, *bold));
        }
    }
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut i = 0usize;
    while i < flat.len() {
        let (ch, bold) = flat[i];
        if matches!(ch, '-' | '\u{2010}') && i > 0 && flat[i - 1].0.is_alphanumeric() {
            let mut j = i + 1;
            while j < flat.len() && flat[j].0.is_whitespace() {
                j += 1;
            }
            if j > i + 1 && j < flat.len() && flat[j].0.is_alphabetic() {
                let mut buf = [0u8; 4];
                push_run(&mut out, ch.encode_utf8(&mut buf), bold);
                i = j;
                continue;
            }
        }
        let mut buf = [0u8; 4];
        push_run(&mut out, ch.encode_utf8(&mut buf), bold);
        i += 1;
    }
    out
}

pub fn normalize_title(text: &str) -> String {
    let norm = normalize_text(text).to_lowercase();
    let mut out = String::new();
    for ch in norm.chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
        }
    }
    out
}

pub fn slugify(text: &str, default: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in text.chars() {
        let c = if ch.is_ascii() { ch } else { '?' };
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            if c == '-' {
                if !last_dash && !out.is_empty() {
                    out.push('-');
                }
                last_dash = true;
            } else {
                out.push(c.to_ascii_lowercase());
                last_dash = false;
            }
        } else if !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches(|c| c == '-' || c == '.' || c == '_').to_string();
    if trimmed.is_empty() { default.to_string() } else { trimmed }
}

pub fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c if (c as u32) == 0x7f => {}
            c => out.push(c),
        }
    }
    out
}

pub fn attr_escape(text: &str) -> String {
    xml_escape(text)
}

/// Convert styled spans into normalized runs, collapsing whitespace and keeping
/// bold runs joined across spaces (so `**Example Name**` stays one emphasis).
pub fn spans_to_runs(spans: &[Span]) -> Vec<(String, bool)> {
    let mut runs: Vec<(String, bool)> = Vec::new();
    let mut started = false;
    let mut pending_space = false;
    for sp in spans {
        let norm = normalize_text(&sp.text);
        let bold = sp.bold;
        for ch in norm.chars() {
            if ch.is_whitespace() {
                if started {
                    pending_space = true;
                }
                continue;
            }
            if started && pending_space {
                push_run(&mut runs, " ", false);
                pending_space = false;
            }
            let mut buf = [0u8; 4];
            push_run(&mut runs, ch.encode_utf8(&mut buf), bold);
            started = true;
        }
    }
    // Coalesce a space between two bold runs into the bold run.
    if runs.len() >= 3 {
        for i in 1..runs.len() - 1 {
            let is_space = runs[i].0.trim().is_empty() && !runs[i].0.is_empty();
            if !runs[i].1 && is_space && runs[i - 1].1 && runs[i + 1].1 {
                runs[i].1 = true;
            }
        }
    }
    let mut merged: Vec<(String, bool)> = Vec::new();
    for (text, bold) in runs {
        if merged.last().map(|r| r.1) == Some(bold) {
            merged.last_mut().unwrap().0.push_str(&text);
        } else {
            merged.push((text, bold));
        }
    }
    join_hyphen_spaces_runs(merged)
}

fn push_run(runs: &mut Vec<(String, bool)>, text: &str, bold: bool) {
    if let Some(last) = runs.last_mut() {
        if last.1 == bold {
            last.0.push_str(text);
            return;
        }
    }
    runs.push((text.to_string(), bold));
}

pub fn runs_text(runs: &[(String, bool)]) -> String {
    let mut out = String::new();
    for (t, _) in runs {
        out.push_str(t);
    }
    out
}

pub fn merge_runs(runs: Vec<(String, bool)>) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for (text, bold) in runs {
        if text.is_empty() { continue; }
        if let Some(last) = out.last_mut() {
            if last.1 == bold {
                last.0.push_str(&text);
                continue;
            }
        }
        out.push((text, bold));
    }
    out
}

pub static SCENE_SPACED_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\*\s*){3,}$").unwrap());
pub static SCENE_DASH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[—–\-]{3,}$").unwrap());
pub static QA_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:Q|A|Question|Answer)\s*:").unwrap());
/// Uppercase speaker/transcript labels such as `ARCHIVIST:` or `HWI NOREE:`.
pub static SPEAKER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Z][A-Z0-9 .'’\-]{0,30}:\s*").unwrap());
pub static BYLINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^by\s+[\w.'’\-]+(?:\s+[\w.'’\-]+){0,6}$").unwrap());
pub static PAGE_NUM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:page\s+)?(?:\d{1,4}|[ivxlcdm]{1,6})$").unwrap());
pub static CAPTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:figure|fig\.?|table|chart|diagram|map|illustration|plate)\s+[0-9ivxlcdm]+").unwrap()
});
pub static BULLET_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[•●○◦▪▫‣⁃]|[-–—*])\s+").unwrap());
// Single-letter markers are limited to lowercase (`a.`, `b.`) so ordinary
// initials/roman tokens like `I.` or `P.` at the start of prose lines are not
// consumed as list markers.  Uppercase letter markers are accepted only when
// the whole list context is clearly a list (see layout list detection).
pub static NUMBERED_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\d{1,3}[.)]|[a-z][.)]|\([0-9a-z]{1,3}\))\s+").unwrap());

pub fn is_speaker_label(text: &str) -> bool {
    QA_RE.is_match(text) || SPEAKER_RE.is_match(text)
}

pub fn is_scene_break(text: &str) -> bool {
    let compact = collapse_ws(text);
    if compact.is_empty() { return false; }
    if SCENE_SPACED_RE.is_match(&compact) { return true; }
    let no_space: String = compact.chars().filter(|c| !c.is_whitespace()).collect();
    if SCENE_DASH_RE.is_match(&no_space) { return true; }
    // Middle-dot / bullet scene dividers such as "· · ·" or "• • •".
    let mut chars = no_space.chars();
    if let Some(first) = chars.next() {
        if matches!(first, '*' | '·' | '•' | '∙') {
            let mut count = 1usize;
            let mut all_same = true;
            for ch in chars {
                if ch != first {
                    all_same = false;
                    break;
                }
                count += 1;
            }
            if all_same && count >= 3 {
                return true;
            }
        }
    }
    false
}

pub fn is_math_char(ch: char) -> bool {
    matches!(ch,
        '∫' | '∑' | '∏' | '√' | '∞' | '≈' | '≠' | '≤' | '≥' | '±' | '∓' | '×' | '÷' |
        '∂' | '∇' | '∈' | '∉' | '⊂' | '⊃' | '∪' | '∩' | '∀' | '∃' | '⇒' | '⇔' | '→' |
        'α' | 'β' | 'γ' | 'δ' | 'ε' | 'θ' | 'λ' | 'μ' | 'π' | 'σ' | 'φ' | 'ω' | 'Δ' | 'Σ' | 'Π' | 'Ω'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_text_expands_ligatures_nbsp_soft_hyphen_and_controls() {
        let input = "ﬁ ﬂ ﬀ ﬃ ﬄ a\u{00A0}b c\u{00AD}d \u{200B}e\u{FEFF}f\tg\nh\u{0002}i";
        assert_eq!(normalize_text(input), "fi fl ff ffi ffl a b cd ef g hi");
    }

    #[test]
    fn xml_escape_handles_markup_characters_and_controls() {
        let out = xml_escape("a & b < c > d \" e ' f\u{0001}g\n");
        assert_eq!(out, "a &amp; b &lt; c &gt; d &quot; e &#39; fg\n");
    }

    #[test]
    fn spans_to_runs_merges_bold_across_inner_space() {
        let spans = vec![
            Span { text: "Hello ".into(), size: 12.0, bold: false, mono: false, math: false },
            Span { text: "Example".into(), size: 12.0, bold: true, mono: false, math: false },
            Span { text: " ".into(), size: 12.0, bold: false, mono: false, math: false },
            Span { text: "Name".into(), size: 12.0, bold: true, mono: false, math: false },
            Span { text: " end".into(), size: 12.0, bold: false, mono: false, math: false },
        ];
        assert_eq!(
            spans_to_runs(&spans),
            vec![
                ("Hello ".to_string(), false),
                ("Example Name".to_string(), true),
                (" end".to_string(), false),
            ]
        );
    }

    #[test]
    fn scene_break_detection_covers_star_dash_and_dot_variants() {
        for yes in ["* * *", "***", "****", "· · ·", "• • •", "---", "— — —", "– – –"] {
            assert!(is_scene_break(yes), "{:?} should be a scene break", yes);
        }
        for no in ["", "A short paragraph.", "* *", ".. .", "x"] {
            assert!(!is_scene_break(no), "{:?} is not a scene break", no);
        }
    }

    #[test]
    fn hyphen_space_joining_and_spaced_dashes() {
        assert_eq!(
            join_hyphen_spaces("a long- awaited mid- afternoon walk well- kept"),
            "a long-awaited mid-afternoon walk well-kept"
        );
        assert_eq!(join_hyphen_spaces("kept - apart — cleanly – spaced"), "kept - apart — cleanly – spaced");
        assert_eq!(join_hyphen_spaces("trailing-"), "trailing-");
        let spans = vec![Span {
            text: "snow- covered".into(),
            size: 12.0,
            bold: false,
            mono: false,
            math: false,
        }];
        assert_eq!(spans_to_runs(&spans), vec![("snow-covered".to_string(), false)]);
    }

    #[test]
    fn list_marker_regex_rejects_prose_initials_and_speaker_labels_match() {
        assert!(NUMBERED_RE.is_match("1. First item"));
        assert!(NUMBERED_RE.is_match("a. Lettered item"));
        assert!(!NUMBERED_RE.is_match("I. Tern's bridge"));
        assert!(!NUMBERED_RE.is_match("P. Harbor Press edition"));
        assert!(is_speaker_label("Q: How does it work?"));
        assert!(is_speaker_label("A: It works well."));
        assert!(is_speaker_label("HARBORMASTER: The lantern is dark."));
        assert!(!is_speaker_label("question: this is ordinary prose"));
    }

    #[test]
    fn title_normalization_and_slugify() {
        assert_eq!(normalize_title("  The Quick, Brown Fox! "), "thequickbrownfox");
        assert_eq!(slugify("  Hello, World!  ", "fallback"), "hello-world");
        assert_eq!(slugify("!!!", "fallback"), "fallback");
        assert_eq!(slugify("Already_safe-Name.v2", "fallback"), "already_safe-name.v2");
    }
}
