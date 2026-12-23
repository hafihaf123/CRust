//! Owned, renderer-agnostic diagnostic data model and builder API.
//!
//! Every compiler pass constructs [`Diagnostic`] values using these types
//! without touching `annotate-snippets` directly. All types are owned and
//! lifetime-free so diagnostics can outlive temporary lexer/parser borrows and
//! be accumulated, sorted, and deduplicated across `--config` runs.

use std::cmp::Ordering;

use crate::ctx::{ByteSpan, FileId, SourceOrigin};
use crate::diag::code::DiagCode;

/// Severity level of a [`Diagnostic`].
///
/// # Ordering
///
/// [`Ord`] represents **display priority**, not numeric magnitude:
/// [`Severity::Error`] < [`Severity::Warning`] < [`Severity::Note`]. Sorting in
/// ascending order therefore places errors before warnings and notes at the same
/// source location.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Severity {
    /// Fatal user-code error that halts compilation at the next stage gate.
    Error,
    /// Non-fatal diagnostic that does not halt compilation on its own.
    Warning,
    /// Standalone informational diagnostic.
    Note,
}

impl Severity {
    const fn rank(self) -> u8 {
        match self {
            Severity::Error => 0,
            Severity::Warning => 1,
            Severity::Note => 2,
        }
    }
}

impl Ord for Severity {
    fn cmp(&self, other: &Self) -> Ordering {
        self.rank().cmp(&other.rank())
    }
}

impl PartialOrd for Severity {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Source coordinate attached to a diagnostic [`Label`], bridging View A and
/// View B locations.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum DiagLocation {
    /// Exact UTF-8 byte interval in a loaded View A `.cr` buffer.
    ByteSpan(ByteSpan),
    /// Line-granular provenance from View B (either a `.cr` line before column
    /// anchoring or an external/synthetic `#include`d header).
    SourceOrigin(SourceOrigin),
}

impl From<ByteSpan> for DiagLocation {
    fn from(value: ByteSpan) -> Self {
        Self::ByteSpan(value)
    }
}

impl From<SourceOrigin> for DiagLocation {
    fn from(value: SourceOrigin) -> Self {
        Self::SourceOrigin(value)
    }
}

impl DiagLocation {
    #[must_use]
    pub fn crust_file_id(&self) -> Option<FileId> {
        match self {
            DiagLocation::ByteSpan(byte_span) => Some(byte_span.file_id()),
            DiagLocation::SourceOrigin(source_origin) => match source_origin {
                SourceOrigin::IncludedHeader { .. } => None,
                SourceOrigin::CrustFile { id, .. } => Some(*id),
            },
        }
    }
}

/// A highlighted source span or provenance marker attached to a [`Diagnostic`].
///
/// An empty `message` (`""`) indicates an unlabeled highlight where the
/// diagnostic's headline already explains the underlined region.
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub enum Label {
    /// Primary offending site, rendered with the diagnostic's main severity style.
    Primary {
        location: DiagLocation,
        message: String,
    },
    /// Supporting context site (such as a prior declaration or expected return
    /// type), rendered with muted context styling.
    Secondary {
        location: DiagLocation,
        message: String,
    },
}

impl Label {
    /// Returns the source location targeted by this label.
    #[must_use]
    pub fn location(&self) -> DiagLocation {
        match self {
            Label::Primary { location, .. } | Label::Secondary { location, .. } => *location,
        }
    }

    /// Returns the label's annotation text, or `""` for an unlabeled highlight.
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Label::Primary { message, .. } | Label::Secondary { message, .. } => message,
        }
    }

    /// Returns `true` if the label is [`Primary`].
    ///
    /// [`Primary`]: Label::Primary
    #[must_use]
    pub fn is_primary(&self) -> bool {
        matches!(self, Self::Primary { .. })
    }
}

/// A single byte-range replacement against a View A `.cr` buffer, used inside
/// a [`Suggestion`].
///
/// Zero-width point spans (`span.is_empty()`) represent pure insertions, while
/// an empty `replacement` represents a deletion.
#[must_use]
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub struct FixEdit {
    span: ByteSpan,
    replacement: String,
}

impl FixEdit {
    /// Creates a new replacement edit covering `span` in View A.
    pub fn new(span: ByteSpan, replacement: impl Into<String>) -> Self {
        Self {
            span,
            replacement: replacement.into(),
        }
    }

    /// Returns the View A byte interval to replace.
    #[must_use]
    pub fn span(&self) -> ByteSpan {
        self.span
    }

    /// Returns the replacement text spliced into [`Self::span`].
    #[must_use]
    pub fn replacement(&self) -> &str {
        &self.replacement
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Hash)]
enum SuggestionApplicability {
    MachineApplicable,
    WithPlaceholders,
}

/// A structured fix suggestion rendered as a diff-style secondary group beneath
/// a [`Diagnostic`].
///
/// Guaranteed to contain at least one [`FixEdit`] by construction. Edits within
/// the same file should be non-overlapping.
#[must_use]
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub struct Suggestion {
    message: String,
    applicability: SuggestionApplicability,
    fixes: Vec<FixEdit>,
}

impl Suggestion {
    /// Creates a suggestion whose edit(s) can be applied verbatim without
    /// manual user input (e.g., inserting a missing `;` on a `trait`).
    pub fn machine_applicable(
        message: impl Into<String>,
        span: ByteSpan,
        replacement: impl Into<String>,
    ) -> Self {
        Self {
            message: message.into(),
            applicability: SuggestionApplicability::MachineApplicable,
            fixes: vec![FixEdit::new(span, replacement)],
        }
    }

    /// Creates a template suggestion containing placeholders the user must
    /// fill in (e.g., adding turbofish type arguments `::<T>`).
    pub fn with_placeholders(
        message: impl Into<String>,
        span: ByteSpan,
        replacement: impl Into<String>,
    ) -> Self {
        Self {
            message: message.into(),
            applicability: SuggestionApplicability::WithPlaceholders,
            fixes: vec![FixEdit::new(span, replacement)],
        }
    }

    /// Appends an additional [`FixEdit`] to a multi-part suggestion (such as
    /// wrapping an expression with opening and closing delimiters).
    pub fn with_edit(mut self, span: ByteSpan, replacement: impl Into<String>) -> Self {
        self.fixes.push(FixEdit::new(span, replacement));
        self
    }

    /// Returns the help headline describing this suggestion.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns the ordered slice of View A replacement edits.
    #[must_use]
    pub fn fixes(&self) -> &[FixEdit] {
        &self.fixes
    }

    /// Returns `true` if this suggestion is safe to apply mechanically without
    /// filling in placeholders.
    #[must_use]
    pub fn is_machine_applicable(&self) -> bool {
        self.applicability == SuggestionApplicability::MachineApplicable
    }
}

/// A complete, self-contained compiler diagnostic ready to be emitted into
/// `DiagBag`.
///
/// Marked `#[must_use]` so constructed diagnostics cannot be silently dropped
/// without being emitted.
#[must_use]
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub struct Diagnostic {
    severity: Severity,
    code: Option<DiagCode>,
    message: String,
    labels: Vec<Label>,
    notes: Vec<String>,
    helps: Vec<String>,
    suggestions: Vec<Suggestion>,
}

impl Diagnostic {
    /// Creates a new diagnostic with the given [`Severity`] and headline
    /// message.
    pub fn new(severity: Severity, message: impl Into<String>) -> Self {
        Self {
            severity,
            message: message.into(),
            code: Option::default(),
            labels: Vec::default(),
            notes: Vec::default(),
            helps: Vec::default(),
            suggestions: Vec::default(),
        }
    }

    /// Creates a diagnostic with [`Severity::Error`].
    pub fn error(message: impl Into<String>) -> Self {
        Self::new(Severity::Error, message)
    }

    /// Creates a diagnostic with [`Severity::Warning`].
    pub fn warning(message: impl Into<String>) -> Self {
        Self::new(Severity::Warning, message)
    }

    /// Creates a diagnostic with [`Severity::Note`].
    pub fn note(message: impl Into<String>) -> Self {
        Self::new(Severity::Note, message)
    }

    /// Attaches a structured [`DiagCode`] (accepting any phase sub-code via
    /// [`Into<DiagCode>`]).
    pub fn with_code(mut self, code: impl Into<DiagCode>) -> Self {
        self.code = Some(code.into());
        self
    }

    /// Attaches a [`Label::Primary`] with an explanatory annotation message.
    pub fn with_primary(
        mut self,
        location: impl Into<DiagLocation>,
        message: impl Into<String>,
    ) -> Self {
        self.labels.push(Label::Primary {
            location: location.into(),
            message: message.into(),
        });
        self
    }

    /// Attaches a [`Label::Secondary`] with an explanatory context message.
    pub fn with_secondary(
        mut self,
        location: impl Into<DiagLocation>,
        message: impl Into<String>,
    ) -> Self {
        self.labels.push(Label::Secondary {
            location: location.into(),
            message: message.into(),
        });
        self
    }

    /// Attaches an unlabeled [`Label::Primary`] highlighting `location`.
    pub fn with_primary_span(mut self, location: impl Into<DiagLocation>) -> Self {
        self.labels.push(Label::Primary {
            location: location.into(),
            message: String::new(),
        });
        self
    }

    /// Attaches an unlabeled [`Label::Secondary`] highlighting `location`.
    pub fn with_secondary_span(mut self, location: impl Into<DiagLocation>) -> Self {
        self.labels.push(Label::Secondary {
            location: location.into(),
            message: String::new(),
        });
        self
    }

    /// Appends a factual trailing `note:` line to the diagnostic.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    /// Appends a prose `help:` line when no exact byte-span [`Suggestion`]
    /// applies.
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.helps.push(help.into());
        self
    }

    /// Appends a structured diff [`Suggestion`] rendered as a secondary group.
    pub fn with_suggestion(mut self, suggestion: Suggestion) -> Self {
        self.suggestions.push(suggestion);
        self
    }

    /// Returns the anchor location used for sorting and primary-file selection.
    ///
    /// Precedence:
    /// 1. The first [`Label::Primary`], if any exists.
    /// 2. Otherwise, the first label overall (e.g., a [`Label::Secondary`]).
    /// 3. `None` for spanless diagnostics.
    #[must_use]
    pub fn primary_location(&self) -> Option<DiagLocation> {
        self.labels
            .iter()
            .find(|l| l.is_primary())
            .or_else(|| self.labels.first())
            .map(Label::location)
    }

    #[must_use]
    pub fn primary_label(&self) -> Option<&Label> {
        self.labels
            .iter()
            .find(|l| l.is_primary())
            .or_else(|| self.labels.first())
    }

    /// Returns the diagnostic's [`Severity`].
    #[must_use]
    pub fn severity(&self) -> Severity {
        self.severity
    }

    /// Returns the diagnostic's optional [`DiagCode`].
    #[must_use]
    pub fn code(&self) -> Option<DiagCode> {
        self.code
    }

    /// Returns the primary headline message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns all attached [`Label`]s in insertion order.
    #[must_use]
    pub fn labels(&self) -> &[Label] {
        &self.labels
    }

    /// Returns all attached `note:` messages in insertion order.
    #[must_use]
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// Returns all attached prose `help:` messages in insertion order.
    #[must_use]
    pub fn helps(&self) -> &[String] {
        &self.helps
    }

    /// Returns all attached structured [`Suggestion`]s in insertion order.
    #[must_use]
    pub fn suggestions(&self) -> &[Suggestion] {
        &self.suggestions
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use crate::ctx::SourceMap;
    use crate::diag::code::{PatchCode, PreprocCode};

    use super::*;

    #[test]
    fn severity_priority_ordering() {
        assert!(Severity::Error < Severity::Warning);
        assert!(Severity::Warning < Severity::Note);
        assert!(Severity::Error < Severity::Note);

        let mut severities = [Severity::Note, Severity::Warning, Severity::Error];
        severities.sort();
        assert_eq!(
            severities,
            [Severity::Error, Severity::Warning, Severity::Note]
        );

        for a in severities {
            for b in severities {
                assert_eq!(a.partial_cmp(&b), Some(a.cmp(&b)));
            }
        }
    }

    #[test]
    fn diag_location_from_conversions() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("main.cr", "int main(void) { return 0; }\n");

        let span = ByteSpan::new(file, 0..3);
        let crust_origin = SourceOrigin::CrustFile { id: file, line: 1 };
        let header_origin = sm.resolve_linemarker(42, "/usr/include/stdio.h", true);

        assert_eq!(DiagLocation::from(span), DiagLocation::ByteSpan(span));
        assert_eq!(
            DiagLocation::from(crust_origin),
            DiagLocation::SourceOrigin(crust_origin)
        );
        assert_eq!(
            DiagLocation::from(header_origin),
            DiagLocation::SourceOrigin(header_origin)
        );
    }

    #[test]
    fn label_accessors_and_empty_messages() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("main.cr", "int x = 1;\n");
        let span_a = ByteSpan::new(file, 0..3);
        let span_b = ByteSpan::new(file, 4..5);

        let diag = Diagnostic::error("bad decl")
            .with_primary(span_a, "here")
            .with_secondary(span_b, "context")
            .with_primary_span(span_a)
            .with_secondary_span(span_b);

        let labels = diag.labels();
        assert_eq!(labels.len(), 4);

        assert!(labels[0].is_primary());
        assert_eq!(labels[0].location(), DiagLocation::ByteSpan(span_a));
        assert_eq!(labels[0].message(), "here");

        assert!(!labels[1].is_primary());
        assert_eq!(labels[1].location(), DiagLocation::ByteSpan(span_b));
        assert_eq!(labels[1].message(), "context");

        assert!(labels[2].is_primary());
        assert_eq!(labels[2].message(), "");

        assert!(!labels[3].is_primary());
        assert_eq!(labels[3].message(), "");
    }

    #[test]
    fn suggestion_builders_and_edit_order() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("expr.cr", "if c return 1;\n");
        let open = ByteSpan::point(file, 5);
        let close = ByteSpan::point(file, 14);

        let machine = Suggestion::machine_applicable("wrap body in braces", open, "{ ")
            .with_edit(close, " }");
        assert!(machine.is_machine_applicable());
        assert_eq!(machine.message(), "wrap body in braces");
        assert_eq!(machine.fixes().len(), 2);
        assert_eq!(machine.fixes()[0], FixEdit::new(open, "{ "));
        assert_eq!(machine.fixes()[0].span(), open);
        assert_eq!(machine.fixes()[0].replacement(), "{ ");
        assert_eq!(machine.fixes()[1], FixEdit::new(close, " }"));

        let placeholder = Suggestion::with_placeholders("specify type argument", open, "::<T>");
        assert!(!placeholder.is_machine_applicable());
        assert_eq!(placeholder.message(), "specify type argument");
        assert_eq!(placeholder.fixes(), &[FixEdit::new(open, "::<T>")]);
    }

    #[test]
    fn diagnostic_constructors_and_fluent_builders() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("mod.cr", "import \"a.cr\"\n");
        let eof = ByteSpan::point(file, 13);

        let suggestion = Suggestion::machine_applicable("add missing semicolon", eof, ";");
        let diag = Diagnostic::error("malformed import directive")
            .with_code(PreprocCode::MalformedImport)
            .with_primary(eof, "expected `;`")
            .with_note("imports must terminate with a semicolon")
            .with_help("add `;` at the end of the import path")
            .with_suggestion(suggestion.clone());

        assert_eq!(diag.severity(), Severity::Error);
        assert_eq!(
            diag.code(),
            Some(DiagCode::from(PreprocCode::MalformedImport))
        );
        assert_eq!(diag.message(), "malformed import directive");
        assert_eq!(diag.labels().len(), 1);
        assert_eq!(diag.notes(), &["imports must terminate with a semicolon"]);
        assert_eq!(diag.helps(), &["add `;` at the end of the import path"]);
        assert_eq!(diag.suggestions(), &[suggestion]);

        let warn = Diagnostic::warning("unclosed pragma");
        assert_eq!(warn.severity(), Severity::Warning);
        assert_eq!(warn.code(), None);
        assert_eq!(warn.labels(), []);
        assert_eq!(warn.notes(), [""; 0]);
        assert_eq!(warn.helps(), [""; 0]);
        assert_eq!(warn.suggestions(), []);

        let note = Diagnostic::note("informational");
        assert_eq!(note.severity(), Severity::Note);
    }

    #[test]
    fn primary_location_precedence() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("a.cr", "int a; int b; int c;\n");
        let span_a = ByteSpan::new(file, 0..6);
        let span_b = ByteSpan::new(file, 7..13);
        let span_c = ByteSpan::new(file, 14..20);

        // Spanless diagnostic has no primary location.
        let spanless = Diagnostic::error("global failure");
        assert_eq!(spanless.primary_location(), None);

        // Only secondary labels -> falls back to the first secondary label.
        let only_secondary = Diagnostic::warning("context only")
            .with_secondary(span_a, "first")
            .with_secondary(span_b, "second");
        assert_eq!(
            only_secondary.primary_location(),
            Some(DiagLocation::ByteSpan(span_a))
        );

        // Primary takes precedence over an earlier secondary label.
        let secondary_then_primary = Diagnostic::error("mismatch")
            .with_secondary(span_a, "defined here")
            .with_primary(span_b, "used here");
        assert_eq!(
            secondary_then_primary.primary_location(),
            Some(DiagLocation::ByteSpan(span_b))
        );

        // Multiple primary labels -> picks the first primary label.
        let multiple_primaries = Diagnostic::error("conflict")
            .with_secondary(span_a, "context")
            .with_primary(span_b, "first primary")
            .with_primary(span_c, "second primary");
        assert_eq!(
            multiple_primaries.primary_location(),
            Some(DiagLocation::ByteSpan(span_b))
        );
    }

    #[test]
    fn equality_and_hashing_for_dedup() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("shared.cr", "#define TRY(x) (x)?\n");
        let span = ByteSpan::new(file, 18..19);

        let build = || {
            Diagnostic::error("CRust syntax inside `#define`")
                .with_code(PatchCode::CrustSyntaxInDefine)
                .with_primary(span, "expanded from macro")
                .with_note("macros cannot contain CRust operators")
        };

        let d1 = build();
        let d2 = build();
        let d_diff_role = Diagnostic::error("CRust syntax inside `#define`")
            .with_code(PatchCode::CrustSyntaxInDefine)
            .with_secondary(span, "expanded from macro")
            .with_note("macros cannot contain CRust operators");
        let d_diff_code = Diagnostic::error("CRust syntax inside `#define`")
            .with_code(PreprocCode::MalformedImport)
            .with_primary(span, "expanded from macro")
            .with_note("macros cannot contain CRust operators");

        assert_eq!(d1, d2);
        assert_ne!(d1, d_diff_role);
        assert_ne!(d1, d_diff_code);

        let mut seen = HashSet::new();
        assert!(seen.insert(d1));
        assert!(!seen.insert(d2));
        assert!(seen.insert(d_diff_role));
        assert!(seen.insert(d_diff_code));
        assert_eq!(seen.len(), 3);
    }
}
