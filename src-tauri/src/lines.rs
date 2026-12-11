//! Splits the byte stream from the collector pipe into lines with a hard length cap.

use hawkbyte_core::wire::MAX_LINE_BYTES;

#[derive(Debug, PartialEq, Eq)]
pub enum LineError {
    /// A line grew past the limit without a newline: the peer is misbehaving.
    TooLong,
}

#[derive(Default)]
pub struct LineSplitter {
    buf: Vec<u8>,
}

impl LineSplitter {
    /// Add bytes; returns every complete line (without its newline).
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, LineError> {
        let mut out = Vec::new();
        for &b in bytes {
            if b == b'\n' {
                out.push(std::mem::take(&mut self.buf));
            } else {
                self.buf.push(b);
                if self.buf.len() > MAX_LINE_BYTES {
                    self.buf.clear();
                    return Err(LineError::TooLong);
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lines_across_chunks() {
        let mut s = LineSplitter::default();
        assert_eq!(s.push(b"abc\nde").unwrap(), vec![b"abc".to_vec()]);
        assert_eq!(s.push(b"f\ngh").unwrap(), vec![b"def".to_vec()]);
        assert_eq!(s.push(b"i\n").unwrap(), vec![b"ghi".to_vec()]);
    }

    #[test]
    fn handles_many_lines_in_one_chunk_and_empty_lines() {
        let mut s = LineSplitter::default();
        let got = s.push(b"a\n\nb\n").unwrap();
        assert_eq!(got, vec![b"a".to_vec(), Vec::new(), b"b".to_vec()]);
        assert!(s.push(b"").unwrap().is_empty());
    }

    #[test]
    fn rejects_a_line_without_newline_that_never_ends() {
        let mut s = LineSplitter::default();
        let blob = vec![b'x'; MAX_LINE_BYTES + 1];
        assert_eq!(s.push(&blob), Err(LineError::TooLong));
    }

    #[test]
    fn a_line_of_exactly_the_limit_is_fine() {
        let mut s = LineSplitter::default();
        let mut blob = vec![b'x'; MAX_LINE_BYTES];
        blob.push(b'\n');
        assert_eq!(s.push(&blob).unwrap().len(), 1);
    }

    #[test]
    fn limit_applies_across_chunks() {
        let mut s = LineSplitter::default();
        let half = vec![b'y'; MAX_LINE_BYTES / 2 + 10];
        assert!(s.push(&half).unwrap().is_empty());
        assert_eq!(s.push(&half), Err(LineError::TooLong));
    }
}
