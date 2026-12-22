use std::cmp::{max, min};
use std::ops::Range;

use crate::ctx::{FileId, HeaderId};

/// A half-open UTF-8 byte interval `[start, end)` within a single View A
/// source buffer owned by [`SourceMap`](crate::ctx::SourceMap).
///
/// Offsets are strictly **UTF-8 byte indices**, never Unicode scalar counts.
/// Zero-width *point spans* (`start == end`) are valid and represent pure
/// insertions (such as `#include` injection or hoisted temporaries) and EOF
/// diagnostic positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ByteSpan {
    pub(super) file_id: FileId,
    pub(super) start: u32,
    pub(super) end: u32,
}

/// 1-based line and column offsets used for diagnostics.
///
/// The `col` offset is **UTF-8 scalar count**.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineCol {
    pub line: u32,
    pub col: u32,
}

/// Provenance of a token or AST node in the shadow-preprocessed stream (View B).
///
/// Driven by `# <line> "<file>" <flags>` linemarkers from the C preprocessor.
/// Used by `parse` to skip function bodies in included C headers and by `patch`
/// to anchor `CRust` rewrites back onto View A lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceOrigin {
    /// Originated from an external `#include`d C header or a synthetic
    /// compiler pseudo-file (e.g., `<built-in>`).
    IncludedHeader {
        /// Registered header entry in [`SourceMap`](crate::ctx::SourceMap).
        id: HeaderId,
        /// 1-based line number reported by the preprocessor (`0` for some
        /// synthetic compiler markers).
        line: u32,
    },
    /// Originated from a loaded `.cr` file or virtual `CRust` buffer.
    CrustFile {
        /// Owning View A buffer in [`SourceMap`](crate::ctx::SourceMap)
        id: FileId,
        /// 1-based line number in View A
        line: u32,
    },
}

impl SourceOrigin {
    /// Returns `true` if the source origin is [`IncludedHeader`].
    ///
    /// [`IncludedHeader`]: SourceOrigin::IncludedHeader
    #[must_use]
    pub fn is_included_header(&self) -> bool {
        matches!(self, Self::IncludedHeader { .. })
    }

    /// Returns `true` if the source origin is [`CrustFile`].
    ///
    /// [`CrustFile`]: SourceOrigin::CrustFile
    #[must_use]
    pub fn is_crust_file(&self) -> bool {
        matches!(self, Self::CrustFile { .. })
    }
}

impl ByteSpan {
    #[must_use]
    pub fn new(file_id: FileId, range: Range<u32>) -> Self {
        debug_assert!(range.start <= range.end);
        Self {
            file_id,
            start: range.start,
            end: range.end,
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    #[must_use]
    pub fn from_usize(file_id: FileId, range: Range<usize>) -> Self {
        debug_assert!(range.start <= range.end && u32::try_from(range.end).is_ok());
        Self::new(file_id, range.start as u32..range.end as u32)
    }

    #[must_use]
    pub fn point(file_id: FileId, offset: u32) -> Self {
        ByteSpan {
            file_id,
            start: offset,
            end: offset,
        }
    }

    #[must_use]
    pub fn len(&self) -> u32 {
        self.end - self.start
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Returns the smallest span covering both `self` and `other`.
    ///
    /// # Panics
    ///
    /// Panics (ICE) if `self` and `other` belong to different [`FileId`]s.
    #[must_use]
    pub fn merge(self, other: Self) -> Self {
        assert!(
            self.file_id == other.file_id,
            "ICE: trying to merge byte spans from different files"
        );
        Self {
            file_id: self.file_id,
            start: min(self.start, other.start),
            end: max(self.end, other.end),
        }
    }

    #[must_use]
    pub fn overlaps(&self, other: Self) -> bool {
        self.file_id == other.file_id && other.start < self.end && other.end > self.start
    }

    #[must_use]
    pub fn contains(&self, offset: u32) -> bool {
        offset >= self.start && offset < self.end
    }

    #[must_use]
    pub fn range(&self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    #[must_use]
    pub fn file_id(&self) -> FileId {
        self.file_id
    }

    #[must_use]
    pub fn start(&self) -> u32 {
        self.start
    }

    #[must_use]
    pub fn end(&self) -> u32 {
        self.end
    }
}

impl From<ByteSpan> for Range<usize> {
    fn from(value: ByteSpan) -> Self {
        value.range()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_ID: FileId = FileId(0);

    #[test]
    fn size_budgets() {
        assert_eq!(size_of::<ByteSpan>(), 12);
        assert_eq!(size_of::<SourceOrigin>(), 12);
        assert_eq!(size_of::<LineCol>(), 8);
    }

    #[test]
    fn point_spans() {
        let offset = 12;
        let point = ByteSpan::point(TEST_ID, offset);

        assert!(point.is_empty());
        assert_eq!(point.len(), 0);
        assert!(!point.contains(offset));
    }

    #[test]
    fn span_half_open_bounds() {
        let start = 10;
        let end = 12;
        let point = ByteSpan::new(TEST_ID, start..end);

        assert!(!point.is_empty());
        assert_eq!(point.len(), end - start);
        assert!(point.contains(start));
        assert!(!point.contains(end));
    }

    #[test]
    fn span_merge_invariants() {
        let point_1 = ByteSpan::point(TEST_ID, 10);
        let point_2 = ByteSpan::point(TEST_ID, 12);

        let range_1 = ByteSpan::new(TEST_ID, 10..12);
        let range_2 = ByteSpan::new(TEST_ID, 15..20);
        let range_3 = ByteSpan::new(TEST_ID, 5..11);
        let range_4 = ByteSpan::new(TEST_ID, 9..13);

        let spans = [point_1, point_2, range_1, range_2, range_3, range_4];

        for span_1 in spans {
            for span_2 in spans {
                assert_eq!(span_1.merge(span_2), span_2.merge(span_1));
            }
        }
    }

    #[test]
    #[should_panic(expected = "byte spans from different files")]
    fn span_merge_different_file_ids() {
        let span_1 = ByteSpan::new(FileId(0), 1..2);
        let span_2 = ByteSpan::new(FileId(1), 2..4);

        let _ = span_1.merge(span_2); // ICE
    }

    #[test]
    fn span_overlaps_edge_cases() {
        let mut span_1 = ByteSpan::new(FileId(0), 1..5);
        let mut span_2 = ByteSpan::new(FileId(1), 2..8);
        assert!(!span_1.overlaps(span_2)); // false for spans across different files

        span_1 = ByteSpan::new(TEST_ID, 0..5);
        span_2 = ByteSpan::new(TEST_ID, 5..10);
        assert!(!span_1.overlaps(span_2)); // false for touching spans

        span_1 = ByteSpan::point(TEST_ID, 5);
        span_2 = ByteSpan::point(TEST_ID, 5);
        assert!(!span_1.overlaps(span_2)); // false for identical point spans

        span_1 = ByteSpan::new(TEST_ID, 2..5);
        span_2 = ByteSpan::new(TEST_ID, 0..10);
        assert!(span_1.overlaps(span_2)); // true for nested spans

        span_1 = ByteSpan::point(TEST_ID, 5);
        span_2 = ByteSpan::new(TEST_ID, 0..10);
        assert!(span_1.overlaps(span_2)); // true for point inside the interval

        span_1 = ByteSpan::point(TEST_ID, 10);
        span_2 = ByteSpan::new(TEST_ID, 0..10);
        assert!(!span_1.overlaps(span_2)); // false for point at the end of the interval
    }
}
