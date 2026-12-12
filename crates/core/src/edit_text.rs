//! Rope-friendly edit payload (avoids duplicating large inverse strings).

use ropey::Rope;

const INLINE_MAX_BYTES: usize = 64;

#[derive(Debug, Clone)]
pub enum EditText {
    Inline(String),
    Chunk(Rope),
}

impl EditText {
    pub fn empty() -> Self {
        Self::Inline(String::new())
    }

    pub fn from_text(s: &str) -> Self {
        if s.len() <= INLINE_MAX_BYTES {
            Self::Inline(s.to_string())
        } else {
            Self::Chunk(Rope::from_str(s))
        }
    }

    pub fn from_rope_slice(slice: ropey::RopeSlice) -> Self {
        if slice.len_bytes() <= INLINE_MAX_BYTES {
            Self::Inline(slice.to_string())
        } else {
            Self::Chunk(slice.into())
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::Inline(s) => s.is_empty(),
            Self::Chunk(r) => r.len_chars() == 0,
        }
    }

    pub fn char_count(&self) -> usize {
        match self {
            Self::Inline(s) => s.chars().count(),
            Self::Chunk(r) => r.len_chars(),
        }
    }

    pub fn append_edit(&mut self, src: &EditText) {
        match src {
            Self::Inline(s) => self.push_str(s),
            Self::Chunk(r) => {
                for chunk in r.chunks() {
                    self.push_str(chunk);
                }
            }
        }
    }

    pub fn push_str(&mut self, s: &str) {
        match self {
            Self::Inline(buf) => {
                if buf.len() + s.len() > INLINE_MAX_BYTES {
                    let mut rope = Rope::from_str(buf);
                    rope.insert(rope.len_chars(), s);
                    *self = Self::Chunk(rope);
                } else {
                    buf.push_str(s);
                }
            }
            Self::Chunk(r) => {
                r.insert(r.len_chars(), s);
            }
        }
    }

    pub fn insert_into_rope(&self, rope: &mut Rope, at: usize) {
        match self {
            Self::Inline(s) => {
                if !s.is_empty() {
                    rope.insert(at, s);
                }
            }
            Self::Chunk(r) => {
                let mut offset = at;
                for chunk in r.chunks() {
                    rope.insert(offset, chunk);
                    offset += chunk.chars().count();
                }
            }
        }
    }

    pub fn byte_len(&self) -> usize {
        match self {
            Self::Inline(s) => s.len(),
            Self::Chunk(r) => r.len_bytes(),
        }
    }

    /// Promote oversized inline payloads to rope chunks (undo inverse normalization).
    pub fn ensure_chunked(&mut self) {
        if let Self::Inline(s) = self {
            if s.len() > INLINE_MAX_BYTES {
                *self = Self::Chunk(Rope::from_str(s));
            }
        }
    }

    pub fn as_str(&self) -> String {
        let mut out = String::new();
        self.append_to_string(&mut out);
        out
    }

    /// Append payload without an intermediate full-buffer `to_string()` on `Chunk`.
    pub fn append_to_string(&self, out: &mut String) {
        match self {
            Self::Inline(s) => out.push_str(s),
            Self::Chunk(r) => {
                for chunk in r.chunks() {
                    out.push_str(chunk);
                }
            }
        }
    }
}

impl Default for EditText {
    fn default() -> Self {
        Self::empty()
    }
}

impl PartialEq for EditText {
    fn eq(&self, other: &Self) -> bool {
        if self.byte_len() != other.byte_len() {
            return false;
        }
        match (self, other) {
            (Self::Inline(a), Self::Inline(b)) => a == b,
            (Self::Chunk(a), Self::Chunk(b)) => {
                if a.len_bytes() != b.len_bytes() {
                    return false;
                }
                let mut ac = a.chunks();
                let mut bc = b.chunks();
                loop {
                    match (ac.next(), bc.next()) {
                        (Some(x), Some(y)) if x == y => {}
                        (None, None) => return true,
                        _ => return false,
                    }
                }
            }
            _ => {
                let mut left = String::new();
                let mut right = String::new();
                self.append_to_string(&mut left);
                other.append_to_string(&mut right);
                left == right
            }
        }
    }
}
