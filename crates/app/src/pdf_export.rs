//! Markdown → PDF via platform print (HTML intermediate).

use std::path::{Path, PathBuf};

use photonix_i18n::t;

use crate::export::markdown_to_html;

const MAX_HTML_BYTES: u64 = 8 * 1024 * 1024;

pub fn export_markdown_to_pdf(md: &str) -> Result<PathBuf, String> {
    let html = markdown_to_html(md);
    export_html_to_pdf(&html)
}

pub fn export_html_to_pdf(html: &str) -> Result<PathBuf, String> {
    let temp_dir = std::env::temp_dir().join("photonix-export");
    std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
    let html_path = temp_dir.join("export.html");
    let pdf_path = temp_dir.join("export.pdf");
    std::fs::write(&html_path, html).map_err(|e| e.to_string())?;
    if html.len() as u64 > MAX_HTML_BYTES {
        return Err(t("export.pdf.too_large"));
    }
    print_html_to_pdf(&html_path, &pdf_path)?;
    if !pdf_path.exists() {
        return Err(t("export.pdf.failed"));
    }
    Ok(pdf_path)
}

fn print_html_to_pdf(html_path: &Path, pdf_path: &Path) -> Result<(), String> {
    let html = html_path.to_string_lossy();
    let pdf = pdf_path.to_string_lossy();
    #[cfg(windows)]
    {
        let candidates = [
            "msedge",
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
            "chrome",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        ];
        for browser in candidates {
            let p = std::path::Path::new(browser);
            if browser.contains('\\') && !p.exists() {
                continue;
            }
            for headless_flag in ["--headless=new", "--headless"] {
                let mut cmd = std::process::Command::new(browser);
                cmd.args([
                    headless_flag,
                    "--disable-gpu",
                    "--no-pdf-header-footer",
                    &format!("--print-to-pdf={pdf}"),
                    html.as_ref(),
                ]);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                if let Ok(status) = cmd.status() {
                    if status.success() {
                        for _ in 0..20 {
                            if pdf_path.exists()
                                && std::fs::metadata(pdf_path)
                                    .map(|m| m.len() > 0)
                                    .unwrap_or(false)
                            {
                                return Ok(());
                            }
                            std::thread::sleep(std::time::Duration::from_millis(100));
                        }
                    }
                }
            }
        }
        Err(t("export.pdf.no_browser"))
    }
    #[cfg(not(windows))]
    {
        #[cfg(target_os = "macos")]
        {
            for browser in [
                "chromium",
                "google-chrome",
                "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            ] {
                let status = std::process::Command::new(browser)
                    .args([
                        "--headless",
                        "--disable-gpu",
                        &format!("--print-to-pdf={pdf}"),
                        html.as_ref(),
                    ])
                    .status();
                if status.map(|s| s.success()).unwrap_or(false) && pdf_path.exists() {
                    return Ok(());
                }
            }
            let status = std::process::Command::new("cupsfilter")
                .args([html.as_ref(), "-o", pdf.as_ref()])
                .status()
                .map_err(|e| e.to_string())?;
            if status.success() && pdf_path.exists() {
                return Ok(());
            }
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            for browser in ["chromium", "chromium-browser", "google-chrome"] {
                let status = std::process::Command::new(browser)
                    .args([
                        "--headless",
                        "--disable-gpu",
                        &format!("--print-to-pdf={pdf}"),
                        html.as_ref(),
                    ])
                    .status();
                if status.map(|s| s.success()).unwrap_or(false) && pdf_path.exists() {
                    return Ok(());
                }
            }
        }
        Err(t("export.pdf.no_browser"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_html_from_markdown() {
        let html = markdown_to_html("# Title\n\nBody");
        assert!(html.contains("<h1>Title</h1>"));
    }

    #[test]
    fn exports_markdown_to_pdf_if_browser_available() {
        if let Ok(pdf) = export_markdown_to_pdf("# Test Title\n\nThis is a test body paragraph.") {
            assert!(pdf.exists());
            assert!(std::fs::metadata(&pdf).unwrap().len() > 0);
            let _ = std::fs::remove_file(pdf);
        }
    }
}
