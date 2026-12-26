#![allow(dead_code)]

pub mod crypto;
pub mod harness;
pub mod pdf;
pub mod validate;

#[macro_export]
macro_rules! pdfium_or_skip {
    () => {{
        match $crate::support::harness::pdfium_lib() {
            Some(path) => path,
            None => {
                eprintln!(
                    "SKIP {}: PDFium library not found; set PDFIUM_PATH or run scripts/fetch-pdfium.sh",
                    module_path!()
                );
                return;
            }
        }
    }};
}
