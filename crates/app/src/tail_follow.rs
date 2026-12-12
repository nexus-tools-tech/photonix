//! Async tail-follow IO (keeps `std::fs` off the UI thread).

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use photonix_core::{encoding_from_label, Buffer, Encoding, StreamDecoder};

const TAIL_READ_CAP: usize = 256 * 1024;

#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum TailPollResult {
    Unchanged,
    FullReload(Buffer),
    Append {
        text: String,
        new_len: u64,
        modified: Option<std::time::SystemTime>,
    },
}

pub fn poll_tail_file(
    path: &Path,
    last_len: u64,
    last_modified: Option<std::time::SystemTime>,
    encoding_label: &str,
) -> anyhow::Result<TailPollResult> {
    let meta = std::fs::metadata(path)?;
    let len = meta.len();
    let modified = meta.modified().ok();
    if len == last_len && modified == last_modified {
        return Ok(TailPollResult::Unchanged);
    }
    if last_len == 0 || len < last_len {
        let buffer = crate::fs_io::load_file(path)?;
        return Ok(TailPollResult::FullReload(buffer));
    }
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(last_len))?;
    let mut chunk = vec![0u8; TAIL_READ_CAP];
    let n = file.read(&mut chunk)?;
    chunk.truncate(n);
    if chunk.is_empty() {
        return Ok(TailPollResult::Unchanged);
    }
    let enc = encoding_from_label(encoding_label.split('(').next().unwrap_or("UTF-8").trim())
        .unwrap_or(Encoding::Utf8);
    let mut decoder = StreamDecoder::new(enc);
    let text = decoder.feed(&chunk, true)?;
    Ok(TailPollResult::Append {
        text,
        new_len: last_len + chunk.len() as u64,
        modified,
    })
}

pub fn encoding_label_from_path_meta(encoding: &str) -> String {
    path_encoding_label(encoding).to_string()
}

pub fn path_encoding_label(buffer_encoding: &str) -> &str {
    buffer_encoding.split('(').next().unwrap_or("UTF-8").trim()
}

#[allow(dead_code)]
pub type TailPath = PathBuf;
