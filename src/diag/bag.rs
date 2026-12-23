use std::rc::Rc;

use rustc_hash::FxHashSet;

use crate::ctx::SourceOrigin::{CrustFile, IncludedHeader};
use crate::ctx::{FileId, HeaderId, SourceMap};
use crate::diag::diagnostic::{DiagLocation, Diagnostic, Severity};

/// Default maximum number of unique [`Severity::Error`] diagnostics stored by
/// [`DiagBag::new`] before subsequent emissions are suppressed.
pub const DEFAULT_MAX_ERRORS: u32 = 50;

/// Central accumulator for user-facing [`Diagnostic`]s across compiler passes.
///
/// Deduplicates identical diagnostics eagerly at [`DiagBag::emit`] time via an
/// internal `Rc`-backed seen set so repeated emissions across multiple
/// `--config` passes neither inflate counts nor consume the error cap budget.
///
/// Diagnostics are kept in insertion order until [`DiagBag::sort`] is called
/// prior to rendering. Once the configured `max_errors` limit is reached,
/// further unseen errors increment [`DiagBag::suppressed_errors`] without being
/// cached, and subsequent warnings and notes are dropped silently.
#[derive(Debug)]
pub struct DiagBag {
    diagnostics: Vec<Rc<Diagnostic>>,
    seen_diagnostics: FxHashSet<Rc<Diagnostic>>,
    error_count: u32,
    warning_count: u32,
    suppressed_events: u32,
    max_errors: Option<u32>,
    error_events: u32,
}

/// Snapshot of a [`DiagBag`]'s error state at a point in compilation.
///
/// Created via [`DiagBag::checkpoint`] and queried with
/// [`DiagBag::has_errors_since`] to check whether a local pass or sub-parse
/// encountered any errors, even if those errors were deduplicated against an
/// earlier `--config` run or suppressed by the error cap.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct DiagCheckpoint(u32);

impl Default for DiagBag {
    fn default() -> Self {
        Self::new()
    }
}

impl DiagBag {
    /// Constructs a new [`DiagBag`] capped at [`DEFAULT_MAX_ERRORS`] unique
    /// stored errors.
    #[must_use]
    pub fn new() -> Self {
        Self {
            diagnostics: Vec::default(),
            seen_diagnostics: FxHashSet::default(),
            error_count: 0,
            warning_count: 0,
            suppressed_events: 0,
            max_errors: Some(DEFAULT_MAX_ERRORS),
            error_events: 0,
        }
    }

    /// Constructs a new [`DiagBag`] with no upper limit on stored errors.
    #[must_use]
    pub fn unlimited() -> Self {
        Self {
            max_errors: None,
            ..Default::default()
        }
    }

    /// Constructs a new [`DiagBag`] capped at `cap` unique stored errors.
    ///
    /// A `cap` of `0` suppresses all stored diagnostics (including warnings
    /// and notes) while still tracking [`DiagBag::has_errors`],
    /// [`DiagBag::suppressed_errors`], and [`DiagCheckpoint`] transitions.
    #[must_use]
    pub fn with_error_cap(cap: u32) -> Self {
        Self {
            max_errors: Some(cap),
            ..Default::default()
        }
    }

    /// Records `diag` in the bag if it has not already been stored and the
    /// error cap has not been reached.
    ///
    /// - **Deduplication:** Identical diagnostics already stored in the bag are
    ///   ignored without allocating or consuming the error cap.
    /// - **Error events:** Every [`Severity::Error`] advances the internal
    ///   monotonic event counter (driving [`DiagBag::has_errors`] and
    ///   [`DiagBag::has_errors_since`]), even when deduplicated or suppressed.
    /// - **Capping:** Once [`DiagBag::error_count`] reaches `max_errors`,
    ///   unseen errors increment [`DiagBag::suppressed_errors`] without being
    ///   added to the seen set, and unseen warnings/notes are dropped.
    pub fn emit(&mut self, diag: Diagnostic) {
        if diag.severity() == Severity::Error {
            self.error_events = self.error_events.saturating_add(1);
        }
        if self.seen_diagnostics.contains(&diag) {
            return;
        }

        let errors_maxed_out = self.max_errors.is_some_and(|max| self.error_count >= max);
        match diag.severity() {
            Severity::Error => {
                if errors_maxed_out {
                    self.suppressed_events = self.suppressed_events.saturating_add(1);
                    return;
                }
                self.error_count = self.error_count.saturating_add(1);
            }
            Severity::Warning => {
                if errors_maxed_out {
                    return;
                }
                self.warning_count = self.warning_count.saturating_add(1);
            }
            Severity::Note => {
                if errors_maxed_out {
                    return;
                }
            }
        }

        let diag_rc = Rc::new(diag);
        self.seen_diagnostics.insert(diag_rc.clone());
        self.diagnostics.push(diag_rc);
    }

    /// Captures a [`DiagCheckpoint`] for later comparison with
    /// [`DiagBag::has_errors_since`].
    #[must_use]
    pub fn checkpoint(&self) -> DiagCheckpoint {
        DiagCheckpoint(self.error_events)
    }

    /// Returns `true` if at least one [`Severity::Error`] was passed to
    /// [`DiagBag::emit`] after `checkpoint` was captured, including
    /// deduplicated repeats and capped errors.
    #[must_use]
    pub fn has_errors_since(&self, checkpoint: DiagCheckpoint) -> bool {
        self.checkpoint() > checkpoint
    }

    /// Stably sorts stored diagnostics into deterministic display order using
    /// `source_map` to resolve View B line origins against View A byte offsets.
    ///
    /// Diagnostics are ordered by primary location bucket:
    /// 1. Loaded `CRust` files by `(FileId, byte_offset, Severity)`, interleaving
    ///    View A [`ByteSpan`](crate::ctx::ByteSpan)s and View B
    ///    [`CrustFile`] lines (`line == 0` maps to offset `0`; out-of-range
    ///    lines sort at the end of the file via `u32::MAX`).
    /// 2. External `#include`d headers by `(HeaderId, line, Severity)`.
    /// 3. Spanless diagnostics by `Severity`.
    ///
    /// Ties preserve original insertion order.
    pub fn sort(&mut self, source_map: &SourceMap) {
        #[derive(PartialEq, Eq, PartialOrd, Ord)]
        enum Key {
            CrustFile(FileId, u32, Severity),
            IncludedHeader(HeaderId, u32, Severity),
            Spanless(Severity),
        }
        self.diagnostics.sort_by_key(|diag| {
            let severity = diag.severity();

            diag.primary_location()
                .map_or(Key::Spanless(severity), |loc| match loc {
                    DiagLocation::ByteSpan(byte_span) => {
                        Key::CrustFile(byte_span.file_id(), byte_span.start(), severity)
                    }
                    DiagLocation::SourceOrigin(source_origin) => match source_origin {
                        IncludedHeader { id, line } => Key::IncludedHeader(id, line, severity),
                        CrustFile { id, line } => Key::CrustFile(
                            id,
                            if line == 0 {
                                0
                            } else {
                                source_map
                                    .line_span_content(id, line)
                                    .map_or(u32::MAX, |span| span.start())
                            },
                            severity,
                        ),
                    },
                })
        });
    }

    /// Returns `true` if any [`Severity::Error`] has been emitted (even if
    /// suppressed by a zero error cap). Warnings and notes do not affect this.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.error_events > 0
    }

    /// Returns the number of unique [`Severity::Error`] diagnostics stored in
    /// the bag (excluding suppressed errors).
    #[must_use]
    pub fn error_count(&self) -> u32 {
        self.error_count
    }

    /// Returns the number of unique [`Severity::Warning`] diagnostics stored
    /// in the bag.
    #[must_use]
    pub fn warning_count(&self) -> u32 {
        self.warning_count
    }

    /// Returns the number of unseen [`Severity::Error`] events dropped after
    /// hitting the configured error cap.
    ///
    /// Because capped errors are not inserted into the deduplication set, this
    /// tracks suppressed error *events* rather than unique errors.
    #[must_use]
    pub fn suppressed_events(&self) -> u32 {
        self.suppressed_events
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.diagnostics.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.diagnostics.is_empty()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Diagnostic> {
        self.diagnostics.iter().map(Rc::as_ref)
    }
}

#[cfg(test)]
mod tests {
    use crate::ctx::ByteSpan;
    use crate::diag::code::{PatchCode, PreprocCode};

    use super::*;

    #[test]
    fn empty_bag_initial_state() {
        for bag in [
            DiagBag::new(),
            DiagBag::default(),
            DiagBag::unlimited(),
            DiagBag::with_error_cap(10),
            DiagBag::with_error_cap(0),
        ] {
            assert!(bag.is_empty());
            assert_eq!(bag.len(), 0);
            assert!(!bag.has_errors());
            assert_eq!(bag.error_count(), 0);
            assert_eq!(bag.warning_count(), 0);
            assert_eq!(bag.suppressed_events(), 0);
            assert_eq!(bag.iter().len(), 0);
        }
    }

    #[test]
    fn emit_counts_and_insertion_order() {
        let mut bag = DiagBag::new();

        bag.emit(Diagnostic::warning("unused import"));
        bag.emit(Diagnostic::note("extra context"));

        // Warnings and notes never mark the bag as errored.
        assert!(!bag.has_errors());
        assert_eq!(bag.error_count(), 0);
        assert_eq!(bag.warning_count(), 1);
        assert_eq!(bag.len(), 2);
        assert!(!bag.is_empty());

        bag.emit(Diagnostic::error("malformed import").with_code(PreprocCode::MalformedImport));

        assert!(bag.has_errors());
        assert_eq!(bag.error_count(), 1);
        assert_eq!(bag.warning_count(), 1);
        assert_eq!(bag.suppressed_events(), 0);
        assert_eq!(bag.len(), 3);

        let iter = bag.iter();
        assert_eq!(iter.len(), 3);
        let messages: Vec<&str> = iter.map(Diagnostic::message).collect();
        assert_eq!(
            messages,
            vec!["unused import", "extra context", "malformed import"]
        );
    }

    #[test]
    fn eager_deduplication_preserves_cap_budget() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("shared.cr", "int a;\nint b;\nint c;\n");
        let span_a = ByteSpan::new(file, 0..6);
        let span_b = ByteSpan::new(file, 7..13);
        let span_c = ByteSpan::new(file, 14..20);

        let err_a = || {
            Diagnostic::error("shared error a")
                .with_code(PreprocCode::MalformedImport)
                .with_primary(span_a, "here")
        };
        let err_b = || {
            Diagnostic::error("shared error b")
                .with_code(PatchCode::CrustSyntaxInDefine)
                .with_primary(span_b, "here")
        };
        let warn_a = || Diagnostic::warning("shared warning").with_primary(span_a, "here");

        let mut bag = DiagBag::with_error_cap(3);

        // First `--config` pass.
        bag.emit(err_a());
        bag.emit(err_b());
        bag.emit(warn_a());

        // Second `--config` pass re-emits the same shared diagnostics.
        bag.emit(err_a());
        bag.emit(err_b());
        bag.emit(warn_a());

        assert_eq!(bag.error_count(), 2);
        assert_eq!(bag.warning_count(), 1);
        assert_eq!(bag.suppressed_events(), 0);
        assert_eq!(bag.len(), 3);

        // A third unique error in an alternate branch still fits within the cap.
        bag.emit(Diagnostic::error("branch-only error").with_primary(span_c, "here"));

        assert_eq!(bag.error_count(), 3);
        assert_eq!(bag.suppressed_events(), 0);
        assert_eq!(bag.len(), 4);
    }

    #[test]
    fn error_cap_suppression_semantics() {
        let mut bag = DiagBag::with_error_cap(2);

        bag.emit(Diagnostic::error("err 1"));
        bag.emit(Diagnostic::error("err 2"));
        assert_eq!(bag.error_count(), 2);
        assert_eq!(bag.suppressed_events(), 0);
        assert_eq!(bag.len(), 2);

        // Re-emitting an already stored error deduplicates before cap suppression.
        bag.emit(Diagnostic::error("err 1"));
        assert_eq!(bag.error_count(), 2);
        assert_eq!(bag.suppressed_events(), 0);

        // Unseen errors past the cap increment `suppressed_errors` on each event.
        bag.emit(Diagnostic::error("err 3"));
        bag.emit(Diagnostic::error("err 3"));
        assert_eq!(bag.error_count(), 2);
        assert_eq!(bag.suppressed_events(), 2);
        assert_eq!(bag.len(), 2);

        // Warnings and notes are dropped silently once the error cap is hit.
        bag.emit(Diagnostic::warning("late warning"));
        bag.emit(Diagnostic::note("late note"));
        assert_eq!(bag.warning_count(), 0);
        assert_eq!(bag.suppressed_events(), 2);
        assert_eq!(bag.len(), 2);
    }

    #[test]
    fn zero_error_cap_suppresses_storage_but_tracks_error_flag() {
        let mut bag = DiagBag::with_error_cap(0);

        bag.emit(Diagnostic::warning("dropped warning"));
        bag.emit(Diagnostic::note("dropped note"));
        assert!(!bag.has_errors());
        assert_eq!(bag.warning_count(), 0);
        assert_eq!(bag.suppressed_events(), 0);
        assert!(bag.is_empty());

        bag.emit(Diagnostic::error("dropped error"));
        assert!(bag.has_errors());
        assert_eq!(bag.error_count(), 0);
        assert_eq!(bag.suppressed_events(), 1);
        assert!(bag.is_empty());
    }

    #[test]
    fn unlimited_bag_stores_past_default_cap() {
        let mut bag = DiagBag::unlimited();
        let total = DEFAULT_MAX_ERRORS + 10;

        for i in 0..total {
            bag.emit(Diagnostic::error(format!("err {i}")));
        }

        assert!(bag.has_errors());
        assert_eq!(bag.error_count(), total);
        assert_eq!(bag.suppressed_events(), 0);
        assert_eq!(bag.len(), total as usize);
    }

    #[test]
    fn checkpoints_track_new_duplicate_and_capped_errors() {
        let mut bag = DiagBag::with_error_cap(1);

        let cp0 = bag.checkpoint();
        assert!(!bag.has_errors_since(cp0));

        // Warnings and notes do not trip checkpoints.
        bag.emit(Diagnostic::warning("warn"));
        bag.emit(Diagnostic::note("note"));
        assert!(!bag.has_errors_since(cp0));
        assert_eq!(bag.checkpoint(), cp0);

        // First stored error trips the checkpoint.
        bag.emit(Diagnostic::error("first error"));
        let cp1 = bag.checkpoint();
        assert!(bag.has_errors_since(cp0));
        assert!(!bag.has_errors_since(cp1));
        assert!(cp0 < cp1);

        // Re-emitting a deduplicated error still trips `cp1`.
        bag.emit(Diagnostic::error("first error"));
        let cp2 = bag.checkpoint();
        assert!(bag.has_errors_since(cp1));
        assert!(!bag.has_errors_since(cp2));
        assert!(cp1 < cp2);

        // Emitting a capped/suppressed error still trips `cp2`.
        bag.emit(Diagnostic::error("capped error"));
        assert!(bag.has_errors_since(cp2));
        assert_eq!(bag.suppressed_events(), 1);
    }

    #[allow(clippy::similar_names)]
    #[test]
    fn sort_orders_buckets_files_offsets_and_severities() {
        let mut sm = SourceMap::new();
        // Line 1: bytes 0..7 ("int a;\n"), Line 2: bytes 7..14 ("int b;\n")
        let file_a = sm.add_virtual("a.cr", "int a;\nint b;\n");
        let file_b = sm.add_virtual("b.cr", "int c;\n");

        let hdr_stdio_0 = sm.resolve_linemarker(0, "/usr/include/stdio.h", true);
        let hdr_stdio_10 = sm.resolve_linemarker(10, "/usr/include/stdio.h", true);
        let hdr_legacy_1 = sm.resolve_linemarker(1, "legacy.h", false);

        let expected: Vec<Diagnostic> = vec![
            // File A: View B line 0 -> offset 0
            Diagnostic::error("a_line0").with_primary(
                CrustFile {
                    id: file_a,
                    line: 0,
                },
                "",
            ),
            // File A: View A span mid-line 1 -> offset 4
            Diagnostic::error("a_l1_span").with_primary(ByteSpan::new(file_a, 4..5), ""),
            // File A: View B line 2 (offset 7) interleaved with View A offset 7 by Severity
            Diagnostic::error("a_l2_err").with_primary(
                CrustFile {
                    id: file_a,
                    line: 2,
                },
                "",
            ),
            Diagnostic::warning("a_l2_warn").with_primary(ByteSpan::new(file_a, 7..10), ""),
            Diagnostic::note("a_l2_note").with_primary(ByteSpan::new(file_a, 7..10), ""),
            // File A: View A span later on line 2 -> offset 11
            Diagnostic::error("a_l2_mid").with_primary(ByteSpan::new(file_a, 11..12), ""),
            // File A: out-of-range View B line -> u32::MAX
            Diagnostic::error("a_oob").with_primary(
                CrustFile {
                    id: file_a,
                    line: 99,
                },
                "",
            ),
            // File B follows File A
            Diagnostic::error("b_l1").with_primary(ByteSpan::new(file_b, 0..3), ""),
            // Included headers ordered by HeaderId, then line number
            Diagnostic::error("stdio_0").with_primary(hdr_stdio_0, ""),
            Diagnostic::error("stdio_10").with_primary(hdr_stdio_10, ""),
            Diagnostic::error("legacy_1").with_primary(hdr_legacy_1, ""),
            // Spanless diagnostics last, ordered by Severity
            Diagnostic::error("spanless_err"),
            Diagnostic::warning("spanless_warn"),
            Diagnostic::note("spanless_note"),
        ];

        // Emit in reverse order to exercise every ordering transition.
        let mut bag = DiagBag::unlimited();
        for diag in expected.iter().rev().cloned() {
            bag.emit(diag);
        }

        bag.sort(&sm);

        let actual_msgs: Vec<&str> = bag.iter().map(Diagnostic::message).collect();
        let expected_msgs: Vec<&str> = expected.iter().map(Diagnostic::message).collect();
        assert_eq!(actual_msgs, expected_msgs);
    }

    #[test]
    fn sort_is_stable_for_equal_keys() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("tie.cr", "int x;\n");
        let span = ByteSpan::new(file, 0..3);

        let mut bag = DiagBag::unlimited();
        bag.emit(Diagnostic::error("spanless first"));
        bag.emit(Diagnostic::error("span first").with_primary(span, "1"));
        bag.emit(Diagnostic::error("spanless second"));
        bag.emit(Diagnostic::error("span second").with_primary(span, "2"));
        bag.emit(Diagnostic::error("span third").with_primary(span, "3"));

        bag.sort(&sm);

        let messages: Vec<&str> = bag.iter().map(Diagnostic::message).collect();
        assert_eq!(
            messages,
            vec![
                "span first",
                "span second",
                "span third",
                "spanless first",
                "spanless second",
            ]
        );
    }
}
