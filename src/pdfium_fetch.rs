//! Pinned, verified PDFium auto-download and per-user cache.
//!
//! When no explicit, bundled, or vendored PDFium library is available, the
//! converter can download the exact pinned `bblanchon/pdfium-binaries`
//! release for the host platform, verify the archive SHA-256, extract only
//! the expected regular-file library member in memory, verify the library
//! SHA-256, and install it atomically into a per-user cache.
//!
//! Security properties:
//! - Fixed HTTPS URLs and pinned archive/library SHA-256 values compiled in.
//! - Archive hash is verified BEFORE any decompression or parsing.
//! - Only the exact expected regular-file tar member is read; absolute paths,
//!   `..`, backslashes, links, devices, FIFOs, duplicate members and
//!   oversized entries are rejected. Nothing else is written to disk.
//! - Extracted library hash (and size for pinned builds) is verified BEFORE
//!   the cache is touched.
//! - Cache reads do not follow symlinks; cache writes use `create_new` temp
//!   files in the same directory, fsync, and atomic rename.
//! - Cache hits are re-verified on every run and require no network access.
//! - Downloads can be disabled with `--no-download` or `PDF2EPUB_NO_DOWNLOAD=1`
//!   (`true`/`yes` also accepted).
//! - `PDF2EPUB_PDFIUM_URL` overrides are only accepted together with explicit
//!   `PDF2EPUB_PDFIUM_SHA256` and `PDF2EPUB_PDFIUM_LIB_SHA256` values; only
//!   HTTPS or loopback HTTP URLs are allowed.

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub const PDFIUM_TAG: &str = "chromium/8230";
/// Maximum compressed archive size accepted from the network (12 MiB).
pub const MAX_ARCHIVE_BYTES: u64 = 12 * 1024 * 1024;
/// Maximum uncompressed library size accepted (32 MiB).
pub const MAX_LIB_BYTES: u64 = 32 * 1024 * 1024;
/// Upper bound on the total decompressed tar stream consumed during parsing.
const MAX_TOTAL_DECOMPRESSED: u64 = 64 * 1024 * 1024;
const MAX_REDIRECTS: usize = 4;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

const ARCHIVE_SHA256_LINUX_X64: &str =
    "c6574db9540041abed514ec5ab51a764a281b9c36bee764b81397ac39ead63a8";
const ARCHIVE_SHA256_MAC_ARM64: &str =
    "ff40366e606f1e8fc60a1bc263794f386ec6ce0c891f714d87f2e7c38e324110";
const ARCHIVE_SHA256_MAC_X64: &str =
    "2904d29403216a75542c0aa4e3a93854962f46d1ec5cbbc1dac4dd5a4c817a0d";
const ARCHIVE_SHA256_WIN_X64: &str =
    "87e9e231c61305fb571cd18e2fa19f9d95a2f3604bd2214a82153da9bfaebdfa";

const ARCHIVE_SIZE_LINUX_X64: u64 = 4_045_160;
const ARCHIVE_SIZE_MAC_ARM64: u64 = 3_755_723;
const ARCHIVE_SIZE_MAC_X64: u64 = 3_989_842;
const ARCHIVE_SIZE_WIN_X64: u64 = 4_169_186;

const LIB_SHA256_LINUX_X64: &str =
    "340067b494c56e33cd99e952cb0f35e34b66e2bc5a92681b877ea3a54162c931";
const LIB_SHA256_MAC_ARM64: &str =
    "ac0ad7e1b5719394147d718318a7d0023adb9b316e51dddffb8c77db09f0be2e";
const LIB_SHA256_MAC_X64: &str =
    "9925aec6bab773c71322c02bc9ae68969d536a4c8ceaa75129bad61dc9ccabe2";
const LIB_SHA256_WIN_X64: &str =
    "1e87882fd4e480fc1ced12d6fb5c1b39f0d920f00a228832422cc8bbc128cb8f";

const LIB_SIZE_LINUX_X64: u64 = 8_284_520;
const LIB_SIZE_MAC_ARM64: u64 = 7_623_872;
const LIB_SIZE_MAC_X64: u64 = 8_080_744;
const LIB_SIZE_WIN_X64: u64 = 7_876_608;

/// Supported prebuilt PDFium targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    LinuxX64,
    MacArm64,
    MacX64,
    WinX64,
}

impl Platform {
    /// Map OS/architecture identifiers (as in `std::env::consts::OS/ARCH`) to
    /// a supported release asset.
    pub fn from_os_arch(os: &str, arch: &str) -> Option<Self> {
        match (os.to_ascii_lowercase().as_str(), arch.to_ascii_lowercase().as_str()) {
            ("linux", "x86_64" | "amd64") => Some(Platform::LinuxX64),
            ("macos" | "darwin", "aarch64" | "arm64") => Some(Platform::MacArm64),
            ("macos" | "darwin", "x86_64" | "amd64") => Some(Platform::MacX64),
            ("windows", "x86_64" | "amd64") => Some(Platform::WinX64),
            _ => None,
        }
    }

    pub fn detect() -> Result<Self, String> {
        Self::from_os_arch(std::env::consts::OS, std::env::consts::ARCH).ok_or_else(|| {
            format!(
                "Automatic PDFium download is not available for this platform (os={}, arch={}); \
                 supported targets are Linux x86_64, macOS arm64, macOS x86_64, and Windows x86_64. \
                 Provide a library with --pdfium-lib PATH or PDFIUM_PATH.",
                std::env::consts::OS,
                std::env::consts::ARCH
            )
        })
    }

    pub fn asset(self) -> &'static str {
        match self {
            Platform::LinuxX64 => "pdfium-linux-x64.tgz",
            Platform::MacArm64 => "pdfium-mac-arm64.tgz",
            Platform::MacX64 => "pdfium-mac-x64.tgz",
            Platform::WinX64 => "pdfium-win-x64.tgz",
        }
    }

    pub fn url(self) -> &'static str {
        match self {
            Platform::LinuxX64 => {
                "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/pdfium-linux-x64.tgz"
            }
            Platform::MacArm64 => {
                "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/pdfium-mac-arm64.tgz"
            }
            Platform::MacX64 => {
                "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/pdfium-mac-x64.tgz"
            }
            Platform::WinX64 => {
                "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/pdfium-win-x64.tgz"
            }
        }
    }

    /// Exact member path inside the release archive.
    pub fn archive_member(self) -> &'static str {
        match self {
            Platform::LinuxX64 => "lib/libpdfium.so",
            Platform::MacArm64 | Platform::MacX64 => "lib/libpdfium.dylib",
            Platform::WinX64 => "bin/pdfium.dll",
        }
    }

    /// File name of the shared library.
    pub fn lib_name(self) -> &'static str {
        match self {
            Platform::LinuxX64 => "libpdfium.so",
            Platform::MacArm64 | Platform::MacX64 => "libpdfium.dylib",
            Platform::WinX64 => "pdfium.dll",
        }
    }

    pub fn archive_sha256(self) -> &'static str {
        match self {
            Platform::LinuxX64 => ARCHIVE_SHA256_LINUX_X64,
            Platform::MacArm64 => ARCHIVE_SHA256_MAC_ARM64,
            Platform::MacX64 => ARCHIVE_SHA256_MAC_X64,
            Platform::WinX64 => ARCHIVE_SHA256_WIN_X64,
        }
    }

    pub fn archive_size(self) -> u64 {
        match self {
            Platform::LinuxX64 => ARCHIVE_SIZE_LINUX_X64,
            Platform::MacArm64 => ARCHIVE_SIZE_MAC_ARM64,
            Platform::MacX64 => ARCHIVE_SIZE_MAC_X64,
            Platform::WinX64 => ARCHIVE_SIZE_WIN_X64,
        }
    }

    pub fn lib_sha256(self) -> &'static str {
        match self {
            Platform::LinuxX64 => LIB_SHA256_LINUX_X64,
            Platform::MacArm64 => LIB_SHA256_MAC_ARM64,
            Platform::MacX64 => LIB_SHA256_MAC_X64,
            Platform::WinX64 => LIB_SHA256_WIN_X64,
        }
    }

    pub fn lib_size(self) -> u64 {
        match self {
            Platform::LinuxX64 => LIB_SIZE_LINUX_X64,
            Platform::MacArm64 => LIB_SIZE_MAC_ARM64,
            Platform::MacX64 => LIB_SIZE_MAC_X64,
            Platform::WinX64 => LIB_SIZE_WIN_X64,
        }
    }

    pub fn pinned_cache_key(self) -> &'static str {
        "chromium-8230"
    }
}

/// Everything needed for one verified download/install target.
#[derive(Clone, Debug)]
pub struct FetchSpec {
    pub platform: Platform,
    pub member: &'static str,
    pub lib_name: &'static str,
    pub url: String,
    pub archive_sha256: String,
    pub lib_sha256: String,
    pub archive_size: Option<u64>,
    pub lib_size: Option<u64>,
    pub cache_key: String,
    /// Pinned archives are hash-authenticated as a whole; their release
    /// tarballs contain headers/docs beside the library. Those safe regular
    /// entries/directories are inspected but never extracted. Custom-pinned
    /// test/mirror archives must contain only the exact expected member.
    pub allow_extra_safe_members: bool,
}

impl FetchSpec {
    pub fn pinned(platform: Platform) -> Self {
        FetchSpec {
            platform,
            member: platform.archive_member(),
            lib_name: platform.lib_name(),
            url: platform.url().to_string(),
            archive_sha256: platform.archive_sha256().to_string(),
            lib_sha256: platform.lib_sha256().to_string(),
            archive_size: Some(platform.archive_size()),
            lib_size: Some(platform.lib_size()),
            cache_key: platform.pinned_cache_key().to_string(),
            allow_extra_safe_members: true,
        }
    }

    /// Build a custom-pinned spec (advanced mirror/testing override). The URL
    /// must be HTTPS or loopback HTTP and both hashes must be supplied.
    pub fn custom(
        platform: Platform,
        url: &str,
        archive_sha256: &str,
        lib_sha256: &str,
    ) -> Result<Self, String> {
        validate_download_url(url)?;
        let archive_sha256 = normalize_sha256("PDF2EPUB_PDFIUM_SHA256", archive_sha256)?;
        let lib_sha256 = normalize_sha256("PDF2EPUB_PDFIUM_LIB_SHA256", lib_sha256)?;
        let cache_key = format!("custom-{}", &archive_sha256[..16]);
        Ok(FetchSpec {
            platform,
            member: platform.archive_member(),
            lib_name: platform.lib_name(),
            url: url.to_string(),
            archive_sha256,
            lib_sha256,
            archive_size: None,
            lib_size: None,
            cache_key,
            allow_extra_safe_members: false,
        })
    }
}

fn normalize_sha256(name: &str, value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "{} must be 64 hexadecimal characters (SHA-256); got {} characters",
            name,
            trimmed.len()
        ));
    }
    Ok(trimmed.to_ascii_lowercase())
}

fn sha256_digest(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex_encode(&sha256_digest(bytes))
}

fn sha_prefix(hash: &str) -> &str {
    &hash[..hash.len().min(16)]
}

/// Validate the download URL policy: HTTPS is always allowed; plain HTTP is
/// allowed only for loopback test/mirror servers (`127.0.0.1` / `localhost`).
pub fn validate_download_url(url: &str) -> Result<(), String> {
    if url.is_empty()
        || !url.is_ascii()
        || url.bytes().any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err("PDFium download URL must be non-empty ASCII without whitespace".to_string());
    }
    if let Some(rest) = url.strip_prefix("https://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.is_empty() || authority.contains('@') {
            return Err(format!("Invalid HTTPS PDFium download URL: {}", url));
        }
        return Ok(());
    }
    if let Some(rest) = url.strip_prefix("http://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.is_empty() || authority.contains('@') {
            return Err(format!("Invalid loopback HTTP PDFium download URL: {}", url));
        }
        let host = match authority.rsplit_once(':') {
            Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
            Some(_) => {
                return Err(format!("Invalid port in loopback HTTP PDFium download URL: {}", url));
            }
            None => authority,
        };
        if host.eq_ignore_ascii_case("127.0.0.1") || host.eq_ignore_ascii_case("localhost") {
            return Ok(());
        }
        return Err(format!(
            "Plain HTTP PDFium download URLs are only allowed for loopback test servers \
             (http://127.0.0.1 or http://localhost); refusing {}",
            url
        ));
    }
    Err(format!(
        "PDFium download URL must use https:// (or loopback http://127.0.0.1 / \
         http://localhost for tests); refusing {}",
        url
    ))
}

/// Resolve the cache root from injected environment lookups. `host_os` uses
/// Rust's `std::env::consts::OS` names (`linux`, `macos`, `windows`).
pub fn cache_root_from_env(
    env: &dyn Fn(&str) -> Option<String>,
    host_os: &str,
    home: Option<&str>,
) -> Result<PathBuf, String> {
    let get = |name: &str| env(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if let Some(dir) = get("PDF2EPUB_CACHE_DIR") {
        return Ok(PathBuf::from(dir));
    }
    let home_path = home
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .or_else(|| get("HOME"))
        .or_else(|| get("USERPROFILE"));
    match host_os.to_ascii_lowercase().as_str() {
        "linux" => {
            if let Some(xdg) = get("XDG_CACHE_HOME") {
                let p = PathBuf::from(&xdg);
                if p.is_absolute() {
                    return Ok(p.join("pdf2epub-rs"));
                }
            }
            let home = home_path.ok_or_else(|| {
                "Could not determine cache directory: set HOME, XDG_CACHE_HOME, or PDF2EPUB_CACHE_DIR"
                    .to_string()
            })?;
            Ok(PathBuf::from(home).join(".cache").join("pdf2epub-rs"))
        }
        "macos" | "darwin" => {
            let home = home_path.ok_or_else(|| {
                "Could not determine cache directory: set HOME or PDF2EPUB_CACHE_DIR".to_string()
            })?;
            Ok(PathBuf::from(home)
                .join("Library")
                .join("Caches")
                .join("pdf2epub-rs"))
        }
        "windows" => {
            if let Some(local) = get("LOCALAPPDATA") {
                return Ok(PathBuf::from(local).join("pdf2epub-rs"));
            }
            let home = home_path.ok_or_else(|| {
                "Could not determine cache directory: set LOCALAPPDATA or PDF2EPUB_CACHE_DIR"
                    .to_string()
            })?;
            Ok(PathBuf::from(home)
                .join("AppData")
                .join("Local")
                .join("pdf2epub-rs"))
        }
        other => Err(format!(
            "Unsupported operating system for PDFium cache directory: {} (set PDF2EPUB_CACHE_DIR)",
            other
        )),
    }
}

pub fn resolve_cache_root() -> Result<PathBuf, String> {
    let env_fn = |name: &str| std::env::var(name).ok();
    cache_root_from_env(&env_fn, std::env::consts::OS, None)
}

/// Cache layout: `<root>/pdfium/<tag-safe>/<libname>`.
pub fn cache_lib_path(cache_root: &Path, cache_key: &str, lib_name: &str) -> PathBuf {
    cache_root.join("pdfium").join(cache_key).join(lib_name)
}

/// Truthy opt-out values: `1`, `true`, `yes` (case-insensitive, trimmed).
pub fn env_flag_is_truthy(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes")
    )
}

pub fn no_download_requested(cli_flag: bool) -> bool {
    if cli_flag {
        return true;
    }
    let val = std::env::var("PDF2EPUB_NO_DOWNLOAD").ok();
    env_flag_is_truthy(val.as_deref())
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Build a fetch spec from explicit override values. All three overrides must
/// be supplied together; otherwise the pinned built-in spec is used.
pub fn spec_from_overrides(
    platform: Platform,
    url: Option<&str>,
    archive_sha256: Option<&str>,
    lib_sha256: Option<&str>,
) -> Result<FetchSpec, String> {
    let url = url.map(str::trim).filter(|v| !v.is_empty());
    let archive = archive_sha256.map(str::trim).filter(|v| !v.is_empty());
    let lib = lib_sha256.map(str::trim).filter(|v| !v.is_empty());
    match (url, archive, lib) {
        (None, None, None) => Ok(FetchSpec::pinned(platform)),
        (Some(url), Some(archive), Some(lib)) => {
            FetchSpec::custom(platform, url, archive, lib)
        }
        _ => {
            let mut missing = Vec::new();
            if url.is_none() {
                missing.push("PDF2EPUB_PDFIUM_URL");
            }
            if archive.is_none() {
                missing.push("PDF2EPUB_PDFIUM_SHA256");
            }
            if lib.is_none() {
                missing.push("PDF2EPUB_PDFIUM_LIB_SHA256");
            }
            Err(format!(
                "Incomplete PDFium download override: PDF2EPUB_PDFIUM_URL, \
                 PDF2EPUB_PDFIUM_SHA256 and PDF2EPUB_PDFIUM_LIB_SHA256 must all be set \
                 together (missing: {}). Custom mirror/test overrides require explicit \
                 archive and library SHA-256 checksums.",
                missing.join(", ")
            ))
        }
    }
}

pub fn spec_from_env() -> Result<FetchSpec, String> {
    let platform = Platform::detect()?;
    let url = env_nonempty("PDF2EPUB_PDFIUM_URL");
    let archive = env_nonempty("PDF2EPUB_PDFIUM_SHA256");
    let lib = env_nonempty("PDF2EPUB_PDFIUM_LIB_SHA256");
    spec_from_overrides(
        platform,
        url.as_deref(),
        archive.as_deref(),
        lib.as_deref(),
    )
}

enum CacheCheck {
    Missing,
    Valid,
    Invalid(String),
}

fn open_nofollow_read(path: &Path) -> io::Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    opts.open(path)
}

fn validate_cached_library(path: &Path, spec: &FetchSpec) -> CacheCheck {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return CacheCheck::Missing,
        Err(e) => return CacheCheck::Invalid(format!("cannot inspect cache file: {}", e)),
    };
    let ft = meta.file_type();
    if ft.is_symlink() {
        return CacheCheck::Invalid("cache path is a symbolic link".to_string());
    }
    if !ft.is_file() {
        return CacheCheck::Invalid("cache path is not a regular file".to_string());
    }
    if meta.len() == 0 || meta.len() > MAX_LIB_BYTES {
        return CacheCheck::Invalid(format!(
            "cached library size {} is outside the allowed range (1-{})",
            meta.len(),
            MAX_LIB_BYTES
        ));
    }
    let mut file = match open_nofollow_read(path) {
        Ok(f) => f,
        Err(e) => return CacheCheck::Invalid(format!("cannot open cache file safely: {}", e)),
    };
    let mut bytes = Vec::new();
    let mut limited = Read::take(&mut file, MAX_LIB_BYTES + 1);
    if let Err(e) = limited.read_to_end(&mut bytes) {
        return CacheCheck::Invalid(format!("cannot read cache file: {}", e));
    }
    if bytes.len() as u64 > MAX_LIB_BYTES {
        return CacheCheck::Invalid("cache file exceeds maximum library size".to_string());
    }
    if let Some(expected_size) = spec.lib_size {
        if bytes.len() as u64 != expected_size {
            return CacheCheck::Invalid(format!(
                "cached library size mismatch (expected {} bytes, got {} bytes)",
                expected_size,
                bytes.len()
            ));
        }
    }
    let got = sha256_hex(&bytes);
    if got != spec.lib_sha256 {
        return CacheCheck::Invalid(format!(
            "cached library SHA-256 mismatch (expected {}..., got {}...)",
            sha_prefix(&spec.lib_sha256),
            sha_prefix(&got)
        ));
    }
    CacheCheck::Valid
}

fn create_dir_secure(path: &Path, recursive: bool) -> Result<(), String> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(format!("create cache directory {}: {}", path.display(), e)),
    }
}

fn ensure_dir_not_symlink(path: &Path, recursive: bool) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            let ft = meta.file_type();
            if ft.is_symlink() {
                return Err(format!(
                    "refusing to use symlink as PDFium cache directory: {}",
                    path.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!(
                    "PDFium cache path is not a directory: {}",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            create_dir_secure(path, recursive)?;
            // Re-check after creation to reject a path replaced by a symlink.
            let meta = fs::symlink_metadata(path)
                .map_err(|e| format!("inspect cache directory {}: {}", path.display(), e))?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(format!(
                    "PDFium cache path is not a plain directory: {}",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) => Err(format!("inspect cache directory {}: {}", path.display(), e)),
    }
}

fn ensure_cache_dir(cache_root: &Path, cache_key: &str) -> Result<PathBuf, String> {
    ensure_dir_not_symlink(cache_root, true)?;
    let pdfium_dir = cache_root.join("pdfium");
    ensure_dir_not_symlink(&pdfium_dir, false)?;
    let key_dir = pdfium_dir.join(cache_key);
    ensure_dir_not_symlink(&key_dir, false)?;
    Ok(key_dir)
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn write_cache_file_atomic(dir: &Path, name: &str, data: &[u8]) -> Result<PathBuf, String> {
    let target = dir.join(name);
    for _ in 0..32 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_name = format!(".{}.tmp-{}-{}-{}", name, std::process::id(), nanos, seq);
        let tmp_path = dir.join(&tmp_name);
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o700);
        }
        let mut file = match opts.open(&tmp_path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!(
                    "create temporary cache file in {}: {}",
                    dir.display(),
                    e
                ))
            }
        };
        let write_result = (|| -> io::Result<()> {
            file.write_all(data)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(0o700))?;
            }
            file.sync_all()?;
            Ok(())
        })();
        drop(file);
        if let Err(e) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "write temporary PDFium cache file {}: {}",
                tmp_path.display(),
                e
            ));
        }
        match fs::rename(&tmp_path, &target) {
            Ok(()) => {
                // Best-effort directory fsync so the rename is durable.
                #[cfg(unix)]
                if let Ok(d) = fs::File::open(dir) {
                    let _ = d.sync_all();
                }
                return Ok(target);
            }
            Err(e) => {
                #[cfg(windows)]
                {
                    if fs::symlink_metadata(&target).is_ok() {
                        if fs::remove_file(&target).is_ok()
                            && fs::rename(&tmp_path, &target).is_ok()
                        {
                            return Ok(target);
                        }
                    }
                }
                let _ = fs::remove_file(&tmp_path);
                return Err(format!(
                    "atomically install PDFium library at {}: {}",
                    target.display(),
                    e
                ));
            }
        }
    }
    Err(format!(
        "could not create a unique temporary cache file in {}",
        dir.display()
    ))
}

struct CapReader<R> {
    inner: R,
    remaining: u64,
    cap: u64,
}

impl<R: Read> CapReader<R> {
    fn new(inner: R, cap: u64) -> Self {
        CapReader {
            inner,
            remaining: cap,
            cap,
        }
    }
}

impl<R: Read> Read for CapReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            let mut probe = [0u8; 1];
            if self.inner.read(&mut probe)? == 0 {
                return Ok(0);
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("decompressed archive exceeds {} byte cap", self.cap),
            ));
        }
        let max = (buf.len() as u64).min(self.remaining) as usize;
        let n = self.inner.read(&mut buf[..max])?;
        self.remaining -= n as u64;
        Ok(n)
    }
}

fn validate_archive_path(raw: &[u8], is_dir: bool) -> Result<String, String> {
    if raw.is_empty() {
        return Err("archive contains an empty member path".to_string());
    }
    if raw[0] == b'/' {
        return Err("archive contains an absolute member path".to_string());
    }
    if raw.iter().any(|&b| b == b'\\' || b == 0 || b < 0x20 || b == 0x7f) {
        return Err("archive contains an unsafe member path character".to_string());
    }
    let text = std::str::from_utf8(raw)
        .map_err(|_| "archive contains a non-UTF-8 member path".to_string())?;
    let trimmed = if is_dir {
        text.strip_suffix('/').unwrap_or(text)
    } else {
        text
    };
    if trimmed.is_empty() || trimmed.contains(':') {
        return Err(format!("archive contains an unsafe member path: {:?}", text));
    }
    for comp in trimmed.split('/') {
        if comp.is_empty() || comp == "." || comp == ".." {
            return Err(format!("archive contains an unsafe member path: {:?}", text));
        }
    }
    if is_dir && text.len() > trimmed.len() + 1 {
        return Err(format!("archive contains an unsafe directory path: {:?}", text));
    }
    Ok(trimmed.to_string())
}

fn read_expected_member(entry: tar::Entry<'_, CapReader<GzDecoder<io::Cursor<&[u8]>>>>, spec: &FetchSpec) -> Result<Vec<u8>, String> {
    let header = entry.header();
    let size = header
        .size()
        .map_err(|e| format!("invalid archive member size: {}", e))?;
    if size == 0 || size > MAX_LIB_BYTES {
        return Err(format!(
            "archive member {} size {} is outside the allowed range (1-{})",
            spec.member, size, MAX_LIB_BYTES
        ));
    }
    if let Some(expected) = spec.lib_size {
        if size != expected {
            return Err(format!(
                "archive member {} size mismatch (expected {} bytes, got {} bytes)",
                spec.member, expected, size
            ));
        }
    }
    let mut data = Vec::with_capacity(size as usize);
    let mut limited = entry.take(MAX_LIB_BYTES + 1);
    limited
        .read_to_end(&mut data)
        .map_err(|e| format!("failed to read archive member {}: {}", spec.member, e))?;
    if data.len() as u64 != size {
        return Err(format!(
            "archive member {} is truncated (declared {} bytes, read {} bytes)",
            spec.member,
            size,
            data.len()
        ));
    }
    if data.len() as u64 > MAX_LIB_BYTES {
        return Err(format!(
            "archive member {} exceeds maximum library size of {} bytes",
            spec.member, MAX_LIB_BYTES
        ));
    }
    Ok(data)
}

/// Parse a gzip-compressed tar stream in memory and return only the bytes of
/// the exact expected regular-file library member.
pub fn extract_library_from_tgz(archive: &[u8], spec: &FetchSpec) -> Result<Vec<u8>, String> {
    if archive.is_empty() {
        return Err("PDFium archive is empty".to_string());
    }
    let gz = GzDecoder::new(io::Cursor::new(archive));
    let capped = CapReader::new(gz, MAX_TOTAL_DECOMPRESSED);
    let mut tar = tar::Archive::new(capped);
    let entries = tar
        .entries()
        .map_err(|e| format!("cannot read PDFium archive: {}", e))?;
    let mut found: Option<Vec<u8>> = None;
    for entry_res in entries {
        let entry = entry_res.map_err(|e| format!("invalid PDFium archive: {}", e))?;
        let entry_type = entry.header().entry_type();
        let is_file = entry_type.is_file();
        let is_dir = entry_type.is_dir();
        if !is_file && !is_dir {
            return Err(format!(
                "PDFium archive contains a disallowed member type (only regular files and directories are allowed): {:?}",
                entry_type
            ));
        }
        let raw_path = entry.path_bytes().into_owned();
        let path = validate_archive_path(&raw_path, is_dir)?;
        if is_file {
            let size = entry
                .header()
                .size()
                .map_err(|e| format!("invalid archive member size: {}", e))?;
            if size > MAX_LIB_BYTES {
                return Err(format!(
                    "archive member {} exceeds maximum allowed size of {} bytes",
                    path, MAX_LIB_BYTES
                ));
            }
            if path == spec.member {
                if found.is_some() {
                    return Err(format!(
                        "PDFium archive contains duplicate member {}",
                        spec.member
                    ));
                }
                found = Some(read_expected_member(entry, spec)?);
            } else if spec.allow_extra_safe_members {
                // Verified pinned archive: validated safe regular member is
                // skipped, never extracted or written to disk.
            } else {
                return Err(format!(
                    "PDFium archive contains unexpected member {} (only {} is allowed)",
                    path, spec.member
                ));
            }
        } else if path == spec.member {
            return Err(format!(
                "PDFium archive contains {} as a directory, not a regular file",
                spec.member
            ));
        } else if !spec.allow_extra_safe_members {
            return Err(format!(
                "PDFium archive contains unexpected directory member {} (only {} is allowed)",
                path, spec.member
            ));
        }
    }
    found.ok_or_else(|| {
        format!(
            "PDFium archive does not contain the expected regular-file member {}",
            spec.member
        )
    })
}

fn resolve_redirect(base: &str, location: &str) -> Result<String, String> {
    let loc = location.trim();
    if loc.is_empty() {
        return Err("redirect response had an empty Location header".to_string());
    }
    if loc.starts_with("https://") || loc.starts_with("http://") {
        return Ok(loc.to_string());
    }
    let (scheme, rest) = base
        .split_once("://")
        .ok_or_else(|| format!("invalid base URL: {}", base))?;
    if let Some(scheme_relative) = loc.strip_prefix("//") {
        return Ok(format!("{}://{}", scheme, scheme_relative));
    }
    let authority = rest.split('/').next().unwrap_or("");
    if loc.starts_with('/') {
        return Ok(format!("{}://{}{}", scheme, authority, loc));
    }
    let base_no_query = base.split(['?', '#']).next().unwrap_or(base);
    let dir_end = base_no_query.rfind('/').map(|i| i + 1).unwrap_or(base_no_query.len());
    let dir = &base_no_query[..dir_end];
    Ok(format!("{}{}", dir, loc))
}

/// Download an archive over HTTPS (or loopback HTTP for tests) with strict
/// timeouts, bounded redirects, and a maximum compressed size.
pub fn download_archive(url: &str) -> Result<Vec<u8>, String> {
    validate_download_url(url)?;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(CONNECT_TIMEOUT)
        .timeout_read(READ_TIMEOUT)
        .timeout_write(WRITE_TIMEOUT)
        .redirects(0)
        .build();
    let mut current = url.to_string();
    for hop in 0..=MAX_REDIRECTS {
        validate_download_url(&current)?;
        let response = match agent.get(&current).call() {
            Ok(r) => r,
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!(
                    "PDFium download failed: HTTP status {} from {}",
                    code, current
                ))
            }
            Err(ureq::Error::Transport(t)) => {
                return Err(format!(
                    "PDFium download failed from {}: {}",
                    current, t
                ))
            }
        };
        let status = response.status();
        if (300..400).contains(&status) {
            if hop == MAX_REDIRECTS {
                return Err(format!(
                    "PDFium download failed: too many redirects (limit {}) starting at {}",
                    MAX_REDIRECTS, url
                ));
            }
            let location = response.header("Location").ok_or_else(|| {
                format!(
                    "PDFium download failed: HTTP status {} redirect without Location from {}",
                    status, current
                )
            })?;
            let next = resolve_redirect(&current, location)?;
            validate_download_url(&next)?;
            current = next;
            continue;
        }
        if status != 200 {
            return Err(format!(
                "PDFium download failed: HTTP status {} from {}",
                status, current
            ));
        }
        if let Some(len_header) = response.header("Content-Length") {
            let declared = len_header.trim().parse::<u64>().map_err(|_| {
                format!(
                    "PDFium download failed: invalid Content-Length {:?} from {}",
                    len_header, current
                )
            })?;
            if declared == 0 || declared > MAX_ARCHIVE_BYTES {
                return Err(format!(
                    "PDFium download size {} exceeds maximum archive size of {} bytes from {}",
                    declared, MAX_ARCHIVE_BYTES, current
                ));
            }
        }
        let mut data = Vec::new();
        let mut reader = response.into_reader().take(MAX_ARCHIVE_BYTES + 1);
        reader.read_to_end(&mut data).map_err(|e| {
            format!(
                "PDFium download read failed from {}: {}",
                current, e
            )
        })?;
        if data.is_empty() {
            return Err(format!("PDFium download from {} was empty", current));
        }
        if data.len() as u64 > MAX_ARCHIVE_BYTES {
            return Err(format!(
                "PDFium download exceeded maximum archive size of {} bytes from {}",
                MAX_ARCHIVE_BYTES, current
            ));
        }
        return Ok(data);
    }
    Err(format!("PDFium download failed from {}", url))
}

fn verify_archive_bytes(archive: &[u8], spec: &FetchSpec) -> Result<(), String> {
    if archive.is_empty() {
        return Err("PDFium archive is empty".to_string());
    }
    if archive.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err(format!(
            "PDFium archive size {} exceeds maximum of {} bytes",
            archive.len(),
            MAX_ARCHIVE_BYTES
        ));
    }
    if let Some(expected_size) = spec.archive_size {
        if archive.len() as u64 != expected_size {
            return Err(format!(
                "PDFium archive size mismatch for {}: expected {} bytes, got {} bytes",
                spec.url,
                expected_size,
                archive.len()
            ));
        }
    }
    let got = sha256_hex(archive);
    if got != spec.archive_sha256 {
        return Err(format!(
            "PDFium archive SHA-256 mismatch for {}: expected {} ({})..., got {} ({})...",
            spec.url,
            spec.archive_sha256,
            sha_prefix(&spec.archive_sha256),
            got,
            sha_prefix(&got)
        ));
    }
    Ok(())
}

fn verify_library_bytes(lib: &[u8], spec: &FetchSpec) -> Result<(), String> {
    if lib.is_empty() || lib.len() as u64 > MAX_LIB_BYTES {
        return Err(format!(
            "Extracted PDFium library size {} is outside the allowed range (1-{})",
            lib.len(),
            MAX_LIB_BYTES
        ));
    }
    if let Some(expected_size) = spec.lib_size {
        if lib.len() as u64 != expected_size {
            return Err(format!(
                "Extracted PDFium library size mismatch for {}: expected {} bytes, got {} bytes",
                spec.member,
                expected_size,
                lib.len()
            ));
        }
    }
    let got = sha256_hex(lib);
    if got != spec.lib_sha256 {
        return Err(format!(
            "PDFium library SHA-256 mismatch for {}: expected {} ({})..., got {} ({})...",
            spec.member,
            spec.lib_sha256,
            sha_prefix(&spec.lib_sha256),
            got,
            sha_prefix(&got)
        ));
    }
    Ok(())
}

fn disabled_error(spec: &FetchSpec, cache_file: &Path, check_desc: Option<&str>) -> String {
    let mut s = format!(
        "Could not locate {}. Automatic PDFium download is disabled (--no-download or \
         PDF2EPUB_NO_DOWNLOAD=1). Provide a local library with --pdfium-lib PATH or \
         PDFIUM_PATH (any compatible PDFium version), place {} beside the executable or \
         under vendor/pdfium/, or enable automatic download by removing --no-download and \
         unsetting PDF2EPUB_NO_DOWNLOAD. Cache path checked: {}",
        spec.lib_name, spec.lib_name, cache_file.display()
    );
    if let Some(desc) = check_desc {
        s.push_str(&format!(" (invalid cache: {})", desc));
    }
    s
}

fn download_error_context(message: String, cache_file: &Path) -> String {
    format!(
        "{}. Nothing was installed. Cache path: {}. Provide a local library with \
         --pdfium-lib PATH or PDFIUM_PATH, or disable automatic download with \
         --no-download / PDF2EPUB_NO_DOWNLOAD=1.",
        message,
        cache_file.display()
    )
}

/// Ensure a verified PDFium library exists in the cache (or download and
/// install it unless disabled) and return its path.
pub fn ensure_cached_pdfium(
    spec: &FetchSpec,
    cache_root: &Path,
    no_download: bool,
) -> Result<PathBuf, String> {
    let cache_file = cache_lib_path(cache_root, &spec.cache_key, spec.lib_name);
    let cache_dir = cache_file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| cache_root.join("pdfium").join(&spec.cache_key));
    let check = validate_cached_library(&cache_file, spec);
    match &check {
        CacheCheck::Valid => return Ok(cache_file),
        CacheCheck::Missing | CacheCheck::Invalid(_) => {}
    }
    if no_download {
        let desc = match &check {
            CacheCheck::Invalid(d) => Some(d.as_str()),
            CacheCheck::Missing => None,
            CacheCheck::Valid => unreachable!(),
        };
        return Err(disabled_error(spec, &cache_file, desc));
    }

    let archive = download_archive(&spec.url)
        .map_err(|e| download_error_context(e, &cache_file))?;
    verify_archive_bytes(&archive, spec)
        .map_err(|e| download_error_context(e, &cache_file))?;
    let lib = extract_library_from_tgz(&archive, spec)
        .map_err(|e| download_error_context(e, &cache_file))?;
    verify_library_bytes(&lib, spec)
        .map_err(|e| download_error_context(e, &cache_file))?;
    let secure_dir = ensure_cache_dir(cache_root, &spec.cache_key)
        .map_err(|e| download_error_context(e, &cache_file))?;
    write_cache_file_atomic(&secure_dir, spec.lib_name, &lib)
        .map_err(|e| download_error_context(e, &cache_file))?;
    Ok(cache_file)
}

/// Host-level entry point used when no local PDFium library was found.
pub fn ensure_cached_pdfium_for_host(no_download: bool) -> Result<PathBuf, String> {
    let spec = spec_from_env()?;
    let cache_root = resolve_cache_root().map_err(|e| {
        format!(
            "{}. Provide a local library with --pdfium-lib PATH or PDFIUM_PATH, or set \
             PDF2EPUB_CACHE_DIR.",
            e
        )
    })?;
    ensure_cached_pdfium(&spec, &cache_root, no_download)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration as StdDuration;

    fn scratch_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "pdf2epub-rs-fetch-{}-{}-{}",
            label,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    #[cfg(unix)]
    fn file_mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn env_map(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: std::collections::HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |name| map.get(name).cloned()
    }

    fn tar_header(name: &str, size: u64, typeflag: u8, linkname: &str) -> [u8; 512] {
        let mut h = [0u8; 512];
        let name_bytes = name.as_bytes();
        assert!(name_bytes.len() <= 100);
        h[..name_bytes.len()].copy_from_slice(name_bytes);
        let mode = b"0000644\0";
        h[100..108].copy_from_slice(mode);
        let uid = b"0000000\0";
        h[108..116].copy_from_slice(uid);
        h[116..124].copy_from_slice(uid);
        let size_str = format!("{:011o}\0", size);
        h[124..136].copy_from_slice(size_str.as_bytes());
        let mtime = b"00000000000\0";
        h[136..148].copy_from_slice(mtime);
        for b in &mut h[148..156] {
            *b = b' ';
        }
        h[156] = typeflag;
        let link_bytes = linkname.as_bytes();
        assert!(link_bytes.len() <= 100);
        h[157..157 + link_bytes.len()].copy_from_slice(link_bytes);
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        let sum: u32 = h.iter().map(|&b| b as u32).sum();
        let checksum = format!("{:06o}\0 ", sum);
        h[148..156].copy_from_slice(checksum.as_bytes());
        h
    }

    fn make_tgz(entries: &[(&str, u8, &[u8], &str)]) -> Vec<u8> {
        let mut tar = Vec::new();
        for (name, typeflag, data, link) in entries {
            tar.extend_from_slice(&tar_header(name, data.len() as u64, *typeflag, link));
            tar.extend_from_slice(data);
            let rem = data.len() % 512;
            if rem != 0 {
                tar.extend(std::iter::repeat(0u8).take(512 - rem));
            }
        }
        tar.extend(std::iter::repeat(0u8).take(1024));
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&tar).unwrap();
        enc.finish().unwrap()
    }

    fn make_oversized_header_tgz(name: &str, declared_size: u64) -> Vec<u8> {
        let mut tar = Vec::new();
        tar.extend_from_slice(&tar_header(name, declared_size, b'0', ""));
        tar.extend(std::iter::repeat(0u8).take(1024));
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&tar).unwrap();
        enc.finish().unwrap()
    }

    struct FakeResponse {
        status: u16,
        body: Vec<u8>,
        length: ResponseLength,
    }

    enum ResponseLength {
        Auto,
        Fixed(u64),
        Omitted,
    }

    fn ok_response(body: Vec<u8>) -> FakeResponse {
        FakeResponse {
            status: 200,
            body,
            length: ResponseLength::Auto,
        }
    }

    struct TestServer {
        base: String,
        hits: Arc<AtomicUsize>,
        stop: Arc<AtomicBool>,
        handle: Option<thread::JoinHandle<()>>,
    }

    impl TestServer {
        fn start<F>(responder: F) -> Self
        where
            F: Fn(&str) -> FakeResponse + Send + 'static,
        {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
            listener.set_nonblocking(true).unwrap();
            let addr = listener.local_addr().unwrap();
            let hits = Arc::new(AtomicUsize::new(0));
            let stop = Arc::new(AtomicBool::new(false));
            let hits_t = Arc::clone(&hits);
            let stop_t = Arc::clone(&stop);
            let handle = thread::spawn(move || {
                while !stop_t.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = serve_once(&mut stream, &responder);
                            hits_t.fetch_add(1, Ordering::SeqCst);
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(StdDuration::from_millis(2));
                        }
                        Err(_) => break,
                    }
                }
            });
            TestServer {
                base: format!("http://127.0.0.1:{}", addr.port()),
                hits,
                stop,
                handle: Some(handle),
            }
        }

        fn url(&self, path: &str) -> String {
            format!("{}{}", self.base, path)
        }

        fn hits(&self) -> usize {
            self.hits.load(Ordering::SeqCst)
        }
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn serve_once<F>(stream: &mut TcpStream, responder: &F) -> io::Result<()>
    where
        F: Fn(&str) -> FakeResponse,
    {
        stream.set_read_timeout(Some(StdDuration::from_secs(2)))?;
        let mut request = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    request.extend_from_slice(&buf[..n]);
                    if request.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                    if request.len() > 64 * 1024 {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut => break,
                Err(_) => break,
            }
        }
        let first = String::from_utf8_lossy(&request);
        let target = first
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or("/")
            .to_string();
        let resp = responder(&target);
        let reason = match resp.status {
            200 => "OK",
            301 => "Moved Permanently",
            302 => "Found",
            404 => "Not Found",
            500 => "Internal Server Error",
            _ => "Status",
        };
        let mut out = Vec::new();
        out.extend_from_slice(
            format!(
                "HTTP/1.1 {} {}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\n",
                resp.status, reason
            )
            .as_bytes(),
        );
        match resp.length {
            ResponseLength::Auto => {
                out.extend_from_slice(format!("Content-Length: {}\r\n", resp.body.len()).as_bytes());
            }
            ResponseLength::Fixed(n) => {
                out.extend_from_slice(format!("Content-Length: {}\r\n", n).as_bytes());
            }
            ResponseLength::Omitted => {}
        }
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(&resp.body);
        let _ = stream.write_all(&out);
        let _ = stream.flush();
        let _ = stream.shutdown(std::net::Shutdown::Both);
        Ok(())
    }

    fn fake_lib_bytes() -> Vec<u8> {
        b"NEUTRAL-TEST-LIBRARY-PAYLOAD-alpha2".repeat(64)
    }

    fn custom_spec_for(
        url: &str,
        tgz: &[u8],
        lib: &[u8],
    ) -> FetchSpec {
        FetchSpec::custom(
            Platform::LinuxX64,
            url,
            &sha256_hex(tgz),
            &sha256_hex(lib),
        )
        .unwrap()
    }

    #[test]
    fn platform_mapping_covers_all_pinned_targets() {
        let linux = Platform::from_os_arch("linux", "x86_64").unwrap();
        assert_eq!(linux, Platform::LinuxX64);
        assert_eq!(linux.asset(), "pdfium-linux-x64.tgz");
        assert_eq!(linux.archive_member(), "lib/libpdfium.so");
        assert_eq!(linux.lib_name(), "libpdfium.so");
        assert_eq!(linux.archive_sha256(), ARCHIVE_SHA256_LINUX_X64);
        assert_eq!(linux.lib_sha256(), LIB_SHA256_LINUX_X64);
        assert_eq!(linux.archive_size(), 4_045_160);
        assert_eq!(linux.lib_size(), 8_284_520);
        assert!(linux.url().starts_with(
            "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/"
        ));

        let mac_arm = Platform::from_os_arch("macos", "aarch64").unwrap();
        assert_eq!(mac_arm, Platform::MacArm64);
        assert_eq!(mac_arm.asset(), "pdfium-mac-arm64.tgz");
        assert_eq!(mac_arm.archive_member(), "lib/libpdfium.dylib");
        assert_eq!(mac_arm.lib_name(), "libpdfium.dylib");
        assert_eq!(mac_arm.archive_sha256(), ARCHIVE_SHA256_MAC_ARM64);
        assert_eq!(mac_arm.lib_sha256(), LIB_SHA256_MAC_ARM64);
        assert_eq!(mac_arm.archive_size(), 3_755_723);
        assert_eq!(mac_arm.lib_size(), 7_623_872);

        let mac_x64 = Platform::from_os_arch("darwin", "x86_64").unwrap();
        assert_eq!(mac_x64, Platform::MacX64);
        assert_eq!(mac_x64.asset(), "pdfium-mac-x64.tgz");
        assert_eq!(mac_x64.archive_member(), "lib/libpdfium.dylib");
        assert_eq!(mac_x64.lib_name(), "libpdfium.dylib");
        assert_eq!(mac_x64.archive_sha256(), ARCHIVE_SHA256_MAC_X64);
        assert_eq!(mac_x64.lib_sha256(), LIB_SHA256_MAC_X64);
        assert_eq!(mac_x64.archive_size(), 3_989_842);
        assert_eq!(mac_x64.lib_size(), 8_080_744);

        let win = Platform::from_os_arch("windows", "x86_64").unwrap();
        assert_eq!(win, Platform::WinX64);
        assert_eq!(win.asset(), "pdfium-win-x64.tgz");
        assert_eq!(win.archive_member(), "bin/pdfium.dll");
        assert_eq!(win.lib_name(), "pdfium.dll");
        assert_eq!(win.archive_sha256(), ARCHIVE_SHA256_WIN_X64);
        assert_eq!(win.lib_sha256(), LIB_SHA256_WIN_X64);
        assert_eq!(win.archive_size(), 4_169_186);
        assert_eq!(win.lib_size(), 7_876_608);

        assert!(Platform::from_os_arch("linux", "aarch64").is_none());
        assert!(Platform::from_os_arch("macos", "x86_64").is_some());

        for p in [
            Platform::LinuxX64,
            Platform::MacArm64,
            Platform::MacX64,
            Platform::WinX64,
        ] {
            let spec = FetchSpec::pinned(p);
            assert!(spec.allow_extra_safe_members);
            assert_eq!(spec.cache_key, "chromium-8230");
            assert_eq!(cache_lib_path(Path::new("/cache"), &spec.cache_key, spec.lib_name),
                PathBuf::from("/cache/pdfium/chromium-8230").join(spec.lib_name));
        }
    }

    #[test]
    fn cache_root_resolution_follows_platform_rules() {
        let linux_xdg = cache_root_from_env(
            &env_map(&[("XDG_CACHE_HOME", "/tmp/xdg-cache"), ("HOME", "/home/tester")]),
            "linux",
            None,
        )
        .unwrap();
        assert_eq!(linux_xdg, PathBuf::from("/tmp/xdg-cache/pdf2epub-rs"));

        let linux_relative_xdg = cache_root_from_env(
            &env_map(&[("XDG_CACHE_HOME", "relative/cache"), ("HOME", "/home/tester")]),
            "linux",
            None,
        )
        .unwrap();
        assert_eq!(linux_relative_xdg, PathBuf::from("/home/tester/.cache/pdf2epub-rs"));

        let linux_home = cache_root_from_env(
            &env_map(&[("HOME", "/home/tester")]),
            "linux",
            None,
        )
        .unwrap();
        assert_eq!(linux_home, PathBuf::from("/home/tester/.cache/pdf2epub-rs"));

        let linux_explicit_home = cache_root_from_env(&env_map(&[]), "linux", Some("/home/arg")).unwrap();
        assert_eq!(linux_explicit_home, PathBuf::from("/home/arg/.cache/pdf2epub-rs"));

        let mac = cache_root_from_env(
            &env_map(&[("HOME", "/Users/tester"), ("XDG_CACHE_HOME", "/tmp/ignored")]),
            "macos",
            None,
        )
        .unwrap();
        assert_eq!(mac, PathBuf::from("/Users/tester/Library/Caches/pdf2epub-rs"));

        let win = cache_root_from_env(
            &env_map(&[("LOCALAPPDATA", "C:\\Users\\tester\\AppData\\Local")]),
            "windows",
            None,
        )
        .unwrap();
        assert_eq!(win, PathBuf::from("C:\\Users\\tester\\AppData\\Local").join("pdf2epub-rs"));

        let override_dir = cache_root_from_env(
            &env_map(&[("PDF2EPUB_CACHE_DIR", "/custom/cache"), ("HOME", "/home/tester")]),
            "linux",
            None,
        )
        .unwrap();
        assert_eq!(override_dir, PathBuf::from("/custom/cache"));

        assert!(cache_root_from_env(&env_map(&[]), "linux", None).is_err());
        assert!(cache_root_from_env(&env_map(&[]), "windows", None).is_err());
    }

    #[test]
    fn opt_out_truthy_values_and_custom_spec_validation() {
        for v in ["1", "true", "TRUE", "yes", " Yes "] {
            assert!(env_flag_is_truthy(Some(v)), "value={}", v);
        }
        for v in ["0", "false", "no", "", "on"] {
            assert!(!env_flag_is_truthy(Some(v)), "value={}", v);
        }
        assert!(!env_flag_is_truthy(None));

        assert!(validate_download_url("https://example.invalid/asset.tgz").is_ok());
        assert!(validate_download_url("http://127.0.0.1:8080/asset.tgz").is_ok());
        assert!(validate_download_url("http://localhost:1234/asset.tgz").is_ok());
        assert!(validate_download_url("http://localhost/asset.tgz").is_ok());
        assert!(validate_download_url("http://127.0.0.1.evil.invalid/asset.tgz").is_err());
        assert!(validate_download_url("http://example.invalid/asset.tgz").is_err());
        assert!(validate_download_url("ftp://example.invalid/asset.tgz").is_err());
        assert!(validate_download_url("https://user@example.invalid/asset.tgz").is_err());
        assert!(validate_download_url("http://user@localhost/asset.tgz").is_err());
        assert_eq!(
            resolve_redirect("https://example.invalid/a/b.tgz", "/c.tgz").unwrap(),
            "https://example.invalid/c.tgz"
        );
        assert_eq!(
            resolve_redirect("https://example.invalid/a/b.tgz", "//cdn.invalid/x.tgz").unwrap(),
            "https://cdn.invalid/x.tgz"
        );
        assert_eq!(
            resolve_redirect("https://example.invalid/a/b.tgz", "c.tgz").unwrap(),
            "https://example.invalid/a/c.tgz"
        );
        assert_eq!(
            resolve_redirect("http://127.0.0.1:9/a/b.tgz", "https://example.invalid/x.tgz").unwrap(),
            "https://example.invalid/x.tgz"
        );

        let sha = "a".repeat(64);
        let sha2 = "b".repeat(64);
        // Missing any of the three overrides is an error once one is set.
        let err = spec_from_overrides(Platform::LinuxX64, Some("https://example.invalid/a.tgz"), None, None)
            .unwrap_err();
        assert!(err.contains("PDF2EPUB_PDFIUM_SHA256"), "err={}", err);
        assert!(err.contains("PDF2EPUB_PDFIUM_LIB_SHA256"), "err={}", err);
        let err = spec_from_overrides(Platform::LinuxX64, Some("https://example.invalid/a.tgz"), Some(&sha), None)
            .unwrap_err();
        assert!(err.contains("PDF2EPUB_PDFIUM_LIB_SHA256"), "err={}", err);
        let err = spec_from_overrides(Platform::LinuxX64, None, Some(&sha), Some(&sha2))
            .unwrap_err();
        assert!(err.contains("PDF2EPUB_PDFIUM_URL"), "err={}", err);
        assert!(FetchSpec::custom(
            Platform::LinuxX64,
            "https://example.invalid/a.tgz",
            "short",
            &sha2
        )
        .is_err());
        let spec = FetchSpec::custom(
            Platform::LinuxX64,
            "http://127.0.0.1:1/a.tgz",
            &sha.to_uppercase(),
            &sha2,
        )
        .unwrap();
        assert_eq!(spec.archive_sha256, sha);
        assert_eq!(spec.lib_sha256, sha2);
        assert_eq!(spec.cache_key, format!("custom-{}", &sha[..16]));
        assert!(!spec.allow_extra_safe_members);

        let pinned = spec_from_overrides(Platform::WinX64, None, None, None).unwrap();
        assert_eq!(pinned.cache_key, "chromium-8230");
        assert_eq!(pinned.lib_name, "pdfium.dll");
    }

    #[test]
    fn download_verify_extract_cache_and_offline_cache_hit() {
        let lib = fake_lib_bytes();
        let tgz = make_tgz(&[("lib/libpdfium.so", b'0', &lib, "")]);
        let server = TestServer::start(move |path| {
            if path == "/asset.tgz" {
                ok_response(tgz.clone())
            } else {
                FakeResponse { status: 404, body: Vec::new(), length: ResponseLength::Auto }
            }
        });
        let spec = custom_spec_for(&server.url("/asset.tgz"), &make_tgz(&[("lib/libpdfium.so", b'0', &lib, "")]), &lib);
        let root = scratch_dir("cache-hit");
        let path = ensure_cached_pdfium(&spec, &root, false).expect("download and install");
        assert_eq!(path, cache_lib_path(&root, &spec.cache_key, "libpdfium.so"));
        assert_eq!(fs::read(&path).unwrap(), lib);
        assert_eq!(server.hits(), 1);
        #[cfg(unix)]
        {
            assert_eq!(file_mode(&path), 0o700);
            assert_eq!(file_mode(&root.join("pdfium")), 0o700);
            assert_eq!(file_mode(&root.join("pdfium").join(&spec.cache_key)), 0o700);
        }
        // No temp files left in the cache directory.
        let leftovers: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "temp leftovers: {:?}", leftovers);
        // Second run validates the cache and makes zero network requests.
        let again = ensure_cached_pdfium(&spec, &root, false).expect("cache hit");
        assert_eq!(again, path);
        assert_eq!(server.hits(), 1, "cache hit must not contact server");
        // Even with download disabled a valid cache is used offline.
        let disabled_hit = ensure_cached_pdfium(&spec, &root, true).expect("offline cache hit");
        assert_eq!(disabled_hit, path);
        assert_eq!(server.hits(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn wrong_archive_and_library_hashes_fail_without_cache_writes() {
        let lib = fake_lib_bytes();
        let tgz = make_tgz(&[("lib/libpdfium.so", b'0', &lib, "")]);
        let server = TestServer::start(move |_| ok_response(tgz.clone()));
        let url = server.url("/asset.tgz");
        let good_archive = sha256_hex(&make_tgz(&[("lib/libpdfium.so", b'0', &lib, "")]));
        let good_lib = sha256_hex(&lib);
        let wrong = "0".repeat(64);

        let bad_archive_spec = FetchSpec::custom(Platform::LinuxX64, &url, &wrong, &good_lib).unwrap();
        let root = scratch_dir("bad-archive");
        let err = ensure_cached_pdfium(&bad_archive_spec, &root, false).unwrap_err();
        assert!(err.contains("archive SHA-256 mismatch"), "err={}", err);
        assert!(err.contains(&root.join("pdfium").display().to_string()), "err={}", err);
        assert!(!root.join("pdfium").exists());
        assert_eq!(server.hits(), 1);

        let bad_lib_spec = FetchSpec::custom(Platform::LinuxX64, &url, &good_archive, &wrong).unwrap();
        let root2 = scratch_dir("bad-lib");
        let err = ensure_cached_pdfium(&bad_lib_spec, &root2, false).unwrap_err();
        assert!(err.contains("library SHA-256 mismatch"), "err={}", err);
        assert!(!root2.join("pdfium").exists());
        assert_eq!(server.hits(), 2);
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&root2);
    }

    #[test]
    fn malicious_or_unexpected_archives_are_rejected() {
        let lib = fake_lib_bytes();
        let lib_hash = sha256_hex(&lib);

        let cases: Vec<(&str, Vec<u8>, &str)> = vec![
            (
                "traversal",
                make_tgz(&[
                    ("../evil.bin", b'0', b"bad", ""),
                    ("lib/libpdfium.so", b'0', &lib, ""),
                ]),
                "unsafe member path",
            ),
            (
                "absolute",
                make_tgz(&[("/lib/libpdfium.so", b'0', &lib, "")]),
                "absolute member path",
            ),
            (
                "symlink",
                make_tgz(&[("lib/libpdfium.so", b'2', b"", "/etc/passwd")]),
                "disallowed member type",
            ),
            (
                "hardlink",
                make_tgz(&[("lib/libpdfium.so", b'1', b"", "lib/libpdfium.so")]),
                "disallowed member type",
            ),
            (
                "fifo",
                make_tgz(&[("lib/libpdfium.so", b'6', b"", "")]),
                "disallowed member type",
            ),
            (
                "wrong-path",
                make_tgz(&[("lib/other.so", b'0', &lib, "")]),
                "unexpected member",
            ),
            (
                "extra-member",
                make_tgz(&[
                    ("lib/libpdfium.so", b'0', &lib, ""),
                    ("extra.txt", b'0', b"extra", ""),
                ]),
                "unexpected member",
            ),
            (
                "duplicate",
                make_tgz(&[
                    ("lib/libpdfium.so", b'0', &lib, ""),
                    ("lib/libpdfium.so", b'0', &lib, ""),
                ]),
                "duplicate member",
            ),
            (
                "missing-member",
                make_tgz(&[("README", b'0', b"hello", "")]),
                "unexpected member",
            ),
            (
                "oversized-member",
                make_oversized_header_tgz("lib/libpdfium.so", MAX_LIB_BYTES + 1),
                "exceeds maximum allowed size",
            ),
        ];

        for (name, tgz, expected) in cases {
            let spec = FetchSpec::custom(
                Platform::LinuxX64,
                "http://127.0.0.1:1/asset.tgz",
                &sha256_hex(&tgz),
                &lib_hash,
            )
            .unwrap();
            let err = match extract_library_from_tgz(&tgz, &spec) {
                Ok(_) => panic!("case {} should fail", name),
                Err(e) => e,
            };
            assert!(
                err.to_lowercase().contains(&expected.to_lowercase()),
                "case {} expected {:?} in err {:?}",
                name,
                expected,
                err
            );
        }

        // A permissive (pinned-style) spec still rejects unsafe member types
        // and extraction returns only the expected member.
        let mut permissive = FetchSpec::custom(
            Platform::LinuxX64,
            "https://example.invalid/x.tgz",
            &sha256_hex(b"a"),
            &lib_hash,
        )
        .unwrap();
        permissive.allow_extra_safe_members = true;
        let tgz = make_tgz(&[
            ("lib/", b'5', b"", ""),
            ("lib/libpdfium.so", b'0', &lib, ""),
        ]);
        let extracted = extract_library_from_tgz(&tgz, &permissive).unwrap();
        assert_eq!(extracted, lib);
    }

    #[test]
    fn custom_archive_rejects_extra_safe_entries_and_pinned_parser_skips_them_safely() {
        let lib = fake_lib_bytes();
        // Pinned spec parser allows other safe regular members/dirs but returns
        // only the expected member bytes.
        let tgz = make_tgz(&[
            ("LICENSE", b'0', b"license text", ""),
            ("lib/libpdfium.so", b'0', &lib, ""),
        ]);
        let custom = FetchSpec::custom(
            Platform::LinuxX64,
            "https://example.invalid/x.tgz",
            &sha256_hex(&tgz),
            &sha256_hex(&lib),
        )
        .unwrap();
        let mut permissive = custom.clone();
        permissive.allow_extra_safe_members = true;
        let extracted = extract_library_from_tgz(&tgz, &permissive).unwrap();
        assert_eq!(extracted, lib);

        // Custom pin requires exactly the expected member.
        let err = extract_library_from_tgz(&tgz, &custom).unwrap_err();
        assert!(err.contains("unexpected member LICENSE"), "err={}", err);

        // Even pinned archives reject unsafe traversal entries.
        let bad = make_tgz(&[
            ("../escape", b'0', b"x", ""),
            ("lib/libpdfium.so", b'0', &lib, ""),
        ]);
        let err = extract_library_from_tgz(&bad, &permissive).unwrap_err();
        assert!(err.contains("unsafe member path"), "err={}", err);
    }

    #[test]
    fn http_failures_and_oversized_or_truncated_responses_fail_closed() {
        // 404 and 500.
        for status in [404u16, 500u16] {
            let server = TestServer::start(move |_| FakeResponse {
                status,
                body: b"error".to_vec(),
                length: ResponseLength::Auto,
            });
            let url = server.url("/asset.tgz");
            let spec = FetchSpec::custom(
                Platform::LinuxX64,
                &url,
                &sha256_hex(b"x"),
                &sha256_hex(b"y"),
            )
            .unwrap();
            let root = scratch_dir(&format!("status-{}", status));
            let err = ensure_cached_pdfium(&spec, &root, false).unwrap_err();
            assert!(err.contains(&format!("HTTP status {}", status)), "err={}", err);
            assert!(!root.join("pdfium").exists());
            let _ = fs::remove_dir_all(&root);
        }

        // Oversized declared Content-Length fails before reading.
        let server = TestServer::start(move |_| FakeResponse {
            status: 200,
            body: Vec::new(),
            length: ResponseLength::Fixed(MAX_ARCHIVE_BYTES + 1),
        });
        let url = server.url("/huge.tgz");
        let spec = FetchSpec::custom(
            Platform::LinuxX64,
            &url,
            &sha256_hex(b"x"),
            &sha256_hex(b"y"),
        )
        .unwrap();
        let root = scratch_dir("oversized-header");
        let err = ensure_cached_pdfium(&spec, &root, false).unwrap_err();
        assert!(err.contains("exceeds maximum archive size"), "err={}", err);
        assert!(!root.join("pdfium").exists());
        let _ = fs::remove_dir_all(&root);

        // Streaming body over the cap without Content-Length also fails.
        let server = TestServer::start(move |_| FakeResponse {
            status: 200,
            body: vec![0u8; (MAX_ARCHIVE_BYTES + 8) as usize],
            length: ResponseLength::Omitted,
        });
        let url = server.url("/stream-huge.tgz");
        let spec = FetchSpec::custom(
            Platform::LinuxX64,
            &url,
            &sha256_hex(b"x"),
            &sha256_hex(b"y"),
        )
        .unwrap();
        let root = scratch_dir("oversized-stream");
        let err = ensure_cached_pdfium(&spec, &root, false).unwrap_err();
        assert!(err.contains("maximum archive size"), "err={}", err);
        assert!(!root.join("pdfium").exists());
        let _ = fs::remove_dir_all(&root);

        // Truncated body (declared larger than sent).
        let server = TestServer::start(move |_| FakeResponse {
            status: 200,
            body: b"only-a-few-bytes".to_vec(),
            length: ResponseLength::Fixed(10_000),
        });
        let url = server.url("/truncated.tgz");
        let spec = FetchSpec::custom(
            Platform::LinuxX64,
            &url,
            &sha256_hex(b"x"),
            &sha256_hex(b"y"),
        )
        .unwrap();
        let root = scratch_dir("truncated");
        let err = ensure_cached_pdfium(&spec, &root, false).unwrap_err();
        assert!(!root.join("pdfium").exists(), "err={}", err);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn tampered_cache_is_rejected_replaced_and_no_download_never_loads_it() {
        let good = fake_lib_bytes();
        let tgz = make_tgz(&[("lib/libpdfium.so", b'0', &good, "")]);
        let server = TestServer::start(move |_| ok_response(tgz.clone()));
        let spec = custom_spec_for(
            &server.url("/asset.tgz"),
            &make_tgz(&[("lib/libpdfium.so", b'0', &good, "")]),
            &good,
        );
        let root = scratch_dir("tamper");
        let cache_path = ensure_cached_pdfium(&spec, &root, false).unwrap();
        assert_eq!(server.hits(), 1);

        // Tamper with cache bytes.
        fs::write(&cache_path, b"tampered-bytes").unwrap();
        let err = ensure_cached_pdfium(&spec, &root, true).unwrap_err();
        assert!(err.contains("disabled"), "err={}", err);
        assert!(err.contains("--pdfium-lib"), "err={}", err);
        assert!(err.contains("PDF2EPUB_NO_DOWNLOAD"), "err={}", err);
        assert_eq!(fs::read(&cache_path).unwrap(), b"tampered-bytes");
        assert_eq!(server.hits(), 1);

        // With download allowed, the tampered cache is replaced atomically.
        let repaired = ensure_cached_pdfium(&spec, &root, false).unwrap();
        assert_eq!(repaired, cache_path);
        assert_eq!(fs::read(&cache_path).unwrap(), good);
        assert_eq!(server.hits(), 2);
        assert!(ensure_cached_pdfium(&spec, &root, true).is_ok());
        assert_eq!(server.hits(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn cache_symlinks_are_not_followed_or_clobbered_targets() {
        use std::os::unix::fs::symlink;
        let good = fake_lib_bytes();
        let tgz = make_tgz(&[("lib/libpdfium.so", b'0', &good, "")]);
        let server = TestServer::start(move |_| ok_response(tgz.clone()));
        let spec = custom_spec_for(
            &server.url("/asset.tgz"),
            &make_tgz(&[("lib/libpdfium.so", b'0', &good, "")]),
            &good,
        );
        let root = scratch_dir("symlink");
        let cache_path = ensure_cached_pdfium(&spec, &root, false).unwrap();
        fs::remove_file(&cache_path).unwrap();
        let victim = root.join("victim.txt");
        fs::write(&victim, b"untouched").unwrap();
        symlink(&victim, &cache_path).unwrap();

        let err = ensure_cached_pdfium(&spec, &root, true).unwrap_err();
        assert!(err.contains("symbolic link"), "err={}", err);
        assert_eq!(fs::read(&victim).unwrap(), b"untouched");

        // Replacing the symlink atomically must not write through to victim.
        let installed = ensure_cached_pdfium(&spec, &root, false).unwrap();
        assert_eq!(installed, cache_path);
        assert!(!fs::symlink_metadata(&cache_path).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&cache_path).unwrap(), good);
        assert_eq!(fs::read(&victim).unwrap(), b"untouched");
        assert_eq!(server.hits(), 2);

        // Cache directory symlink is rejected instead of written through.
        let root2 = scratch_dir("symlink-dir");
        let outside = root2.join("outside");
        fs::create_dir_all(&outside).unwrap();
        symlink(&outside, root2.join("pdfium")).unwrap();
        let err = ensure_cached_pdfium(&spec, &root2, false).unwrap_err();
        assert!(err.contains("symlink"), "err={}", err);
        assert!(fs::read_dir(&outside).unwrap().next().is_none());
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&root2);
    }

    #[test]
    fn pinned_spec_and_disabled_missing_error_are_actionable() {
        let spec = FetchSpec::pinned(Platform::LinuxX64);
        let root = scratch_dir("disabled");
        let err = ensure_cached_pdfium(&spec, &root, true).unwrap_err();
        assert!(err.contains("--pdfium-lib"), "err={}", err);
        assert!(err.contains("PDFIUM_PATH"), "err={}", err);
        assert!(err.contains("--no-download"), "err={}", err);
        assert!(err.contains("PDF2EPUB_NO_DOWNLOAD"), "err={}", err);
        assert!(err.contains("pdfium/chromium-8230/libpdfium.so"), "err={}", err);
        assert!(!root.join("pdfium").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
