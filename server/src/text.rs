use tower_lsp::lsp_types::{Position, Range};

/// Byte-offset to LSP UTF-16 `Position` index for a single source document.
#[derive(Debug, Clone)]
pub struct LineIndex {
    line_starts: Vec<usize>,
    len: usize,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut line_starts = vec![0];
        for (idx, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(idx + 1);
            }
        }
        Self {
            line_starts,
            len: text.len(),
        }
    }

    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    pub fn line_start(&self, line: usize) -> Option<usize> {
        self.line_starts.get(line).copied()
    }

    /// Convert a UTF-8 byte offset to an LSP UTF-16 `Position`.
    pub fn offset_to_position(&self, text: &str, offset: usize) -> Position {
        let clamped = clamp_char_boundary(text, offset.min(self.len));
        let line = match self.line_starts.binary_search(&clamped) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line];
        let slice = &text[line_start..clamped];
        let utf16_col: usize = slice.chars().map(char::len_utf16).sum();
        Position::new(line as u32, utf16_col as u32)
    }

    /// Convert an LSP UTF-16 `Position` to a UTF-8 byte offset.
    pub fn position_to_offset(&self, text: &str, pos: Position) -> usize {
        let line = pos.line as usize;
        if line >= self.line_starts.len() {
            return self.len;
        }
        let start = self.line_starts[line];
        let end = self.line_starts.get(line + 1).copied().unwrap_or(self.len);
        let line_slice = &text[start..end];
        let mut utf16 = 0u32;
        let mut byte_off = 0usize;
        for ch in line_slice.chars() {
            if ch == '\n' || ch == '\r' {
                break;
            }
            if utf16 >= pos.character {
                break;
            }
            utf16 += ch.len_utf16() as u32;
            byte_off += ch.len_utf8();
        }
        start + byte_off
    }

    pub fn span_to_range(&self, text: &str, start: usize, end: usize) -> Range {
        Range::new(
            self.offset_to_position(text, start),
            self.offset_to_position(text, end.max(start)),
        )
    }
}

pub fn clamp_char_boundary(text: &str, mut offset: usize) -> usize {
    if offset > text.len() {
        offset = text.len();
    }
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

pub fn is_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

pub fn is_ident_continue(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Extract the identifier word at `offset`, returning `(word, start_byte, end_byte)`.
pub fn word_at_offset(text: &str, offset: usize) -> Option<(String, usize, usize)> {
    if text.is_empty() {
        return None;
    }
    let bytes = text.as_bytes();
    let mut idx = offset.min(bytes.len());
    if idx == bytes.len() && idx > 0 {
        idx -= 1;
    }
    if idx < bytes.len() && !is_ident_continue(bytes[idx] as char) {
        if idx > 0 && is_ident_continue(bytes[idx - 1] as char) {
            idx -= 1;
        } else {
            return None;
        }
    }
    let mut start = idx;
    while start > 0 && is_ident_continue(bytes[start - 1] as char) {
        start -= 1;
    }
    // Include Blood raw identifier prefix `r#` when immediately preceding.
    if start >= 2 && &text[start - 2..start] == "r#" {
        start -= 2;
    }
    let mut end = idx;
    while end < bytes.len() && is_ident_continue(bytes[end] as char) {
        end += 1;
    }
    if start == end {
        return None;
    }
    Some((text[start..end].to_string(), start, end))
}

/// Extract a dot-qualified chain (e.g. `std.sys.Fs`) ending at or containing `offset`.
pub fn qualified_path_at_offset(text: &str, offset: usize) -> Option<(String, usize, usize)> {
    let (_, w_start, w_end) = word_at_offset(text, offset)?;
    let bytes = text.as_bytes();
    let mut start = w_start;
    while start > 0 {
        if bytes[start - 1] == b'.' {
            let mut seg = start - 1;
            while seg > 0 && is_ident_continue(bytes[seg - 1] as char) {
                seg -= 1;
            }
            if seg >= 2 && &text[seg - 2..seg] == "r#" {
                seg -= 2;
            }
            if seg < start - 1 {
                start = seg;
                continue;
            }
        }
        break;
    }
    Some((text[start..w_end].to_string(), start, w_end))
}

/// Extract the dot-chain immediately before the `.` at or preceding `offset`,
/// e.g. for `std.sys.F|` returns `Some(("std.sys", "F"))`.
pub fn dot_prefix_before_offset(text: &str, offset: usize) -> Option<(String, String)> {
    let clamped = clamp_char_boundary(text, offset);
    let prefix = &text[..clamped];
    let bytes = prefix.as_bytes();
    let mut i = bytes.len();

    // Consume any partial identifier typed after the dot
    while i > 0 && is_ident_continue(bytes[i - 1] as char) {
        i -= 1;
    }
    if i >= 2 && &prefix[i - 2..i] == "r#" {
        i -= 2;
    }
    let partial = prefix[i..].to_string();

    if i == 0 || bytes[i - 1] != b'.' {
        return None;
    }
    let dot_pos = i - 1;
    // Ignore `..` and `..=` range operators
    if dot_pos > 0 && bytes[dot_pos - 1] == b'.' {
        return None;
    }

    // Walk backward across chained identifiers and dots (skipping simple `()` call suffixes)
    let mut start = dot_pos;
    let mut depth = 0i32;
    while start > 0 {
        let ch = bytes[start - 1] as char;
        if ch == ')' {
            depth += 1;
            start -= 1;
        } else if ch == '(' && depth > 0 {
            depth -= 1;
            start -= 1;
        } else if depth > 0 || is_ident_continue(ch) || ch == '.' || ch == '#' {
            start -= 1;
        } else if ch == '?' && !(start >= 2 && bytes[start - 2] == b'?') {
            // Try-propagate postfix (`expr?.field`): keep it in the receiver
            // so inference unwraps Result/Option. `??` is the fallback
            // operator and stays a boundary.
            start -= 1;
        } else {
            break;
        }
    }

    let receiver = prefix[start..dot_pos].trim().to_string();
    Some((receiver, partial))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_index_roundtrip_ascii_and_utf16() {
        let src = "let a = 1\nlet b = \"😀ok\"\n";
        let idx = LineIndex::new(src);
        let ok_byte = src.find("ok").unwrap();
        let pos = idx.offset_to_position(src, ok_byte);
        assert_eq!(pos.line, 1);
        // `let b = "` (9) + `😀` (2 UTF-16 units) = 11
        assert_eq!(pos.character, 11);
        assert_eq!(idx.position_to_offset(src, pos), ok_byte);
    }

    #[test]
    fn dot_prefix_includes_try_propagate() {
        let src = "let b = m.get_cloned(\"x\")?.na";
        assert_eq!(
            dot_prefix_before_offset(src, src.len()),
            Some(("m.get_cloned(\"x\")?".to_string(), "na".to_string()))
        );
    }

    #[test]
    fn dot_prefix_extracts_chain() {
        let src = "let x = std.sys.Fs.re";
        assert_eq!(
            dot_prefix_before_offset(src, src.len()),
            Some(("std.sys.Fs".to_string(), "re".to_string()))
        );
    }

    #[test]
    fn qualified_path_handles_raw_ident() {
        let src = "std.r#test.TempDir";
        let off = src.find("TempDir").unwrap() + 2;
        assert_eq!(
            qualified_path_at_offset(src, off).map(|(s, _, _)| s),
            Some("std.r#test.TempDir".to_string())
        );
    }
}
