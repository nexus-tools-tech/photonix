use thiserror::Error;

#[derive(Debug, Error)]
pub enum PdfError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("The PDF document is password-protected and requires a password to open")]
    NeedsPassword,

    #[error("The password provided is incorrect")]
    WrongPassword,

    #[error("Invalid PDF format or corrupted document: {0}")]
    InvalidPdf(String),

    #[error("Requested page {requested} is out of range (total pages: {total})")]
    PageOutOfRange { requested: u32, total: u32 },

    #[error("Rendering failed: {0}")]
    RenderError(String),

    #[error("Text extraction failed: {0}")]
    TextExtractError(String),

    #[error("Markdown export failed: {0}")]
    ExportError(String),
}

pub type Result<T> = std::result::Result<T, PdfError>;
