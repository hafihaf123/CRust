//! Diagnostic rendering adapter backed by `annotate-snippets`.
//!
//! This module is the sole isolation boundary for `annotate-snippets`: no
//! external rendering types leak through its public API. All rendering is pure
//! and deterministic—environment variables (`NO_COLOR`, `TERM`) and TTY widths
//! are never inspected here; callers construct an explicit [`RenderConfig`]
//! instead.

use std::fmt::Write;
use std::io;
use std::ops::Range;
use std::path::Path;

use annotate_snippets::renderer::DecorStyle;
use annotate_snippets::{
    Annotation, AnnotationKind, Element, Group, Level, Origin, Patch, Snippet,
};

use crate::ctx::{ByteSpan, FileId, SourceMap, SourceOrigin};
use crate::diag::bag::DiagBag;
use crate::diag::diagnostic::{DiagLocation, Diagnostic, FixEdit, Label, Severity, Suggestion};

/// ANSI color policy used when formatting diagnostics.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorMode {
    /// Emit plain text with zero ANSI escape sequences (suited for pipes,
    /// `NO_COLOR`, and snapshot tests).
    Plain,
    /// Emit ANSI-styled terminal output.
    Styled,
}

impl ColorMode {
    fn into_renderer(self) -> annotate_snippets::Renderer {
        match self {
            Self::Plain => annotate_snippets::Renderer::plain(),
            Self::Styled => annotate_snippets::Renderer::styled(),
        }
    }
}

/// Box-drawing character set used for snippet gutters and connectors.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DecorMode {
    /// Unicode box-drawing characters (`╭▸`, `│`, `╰`).
    Unicode,
    /// Plain ASCII fallback characters (`-->`, `|`, `=`).
    Ascii,
}

impl DecorMode {
    fn into_style(self) -> DecorStyle {
        match self {
            Self::Unicode => DecorStyle::Unicode,
            Self::Ascii => DecorStyle::Ascii,
        }
    }
}

/// Pure formatting configuration for constructing a [`Renderer`].
///
/// Defaults to [`ColorMode::Styled`], [`DecorMode::Unicode`], automatic
/// folding of long spans enabled, and the backend's default terminal width.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RenderConfig {
    color: ColorMode,
    decor: DecorMode,
    fold: bool,
    term_width: Option<usize>,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderConfig {
    /// Constructs the default interactive terminal configuration
    /// ([`ColorMode::Styled`], [`DecorMode::Unicode`], folding enabled,
    /// default terminal width).
    #[must_use]
    pub fn new() -> Self {
        Self {
            color: ColorMode::Styled,
            decor: DecorMode::Unicode,
            fold: true,
            term_width: None,
        }
    }

    /// Constructs a deterministic plain-text preset ([`ColorMode::Plain`],
    /// [`DecorMode::Ascii`], folding enabled, 100-column width) suitable for
    /// snapshot testing and non-interactive output.
    #[must_use]
    pub fn plain() -> Self {
        Self {
            color: ColorMode::Plain,
            decor: DecorMode::Ascii,
            fold: true,
            term_width: Some(100),
        }
    }

    /// Overrides the [`ColorMode`] for rendered reports.
    #[must_use]
    pub fn with_color(mut self, color: ColorMode) -> Self {
        self.color = color;
        self
    }

    /// Overrides the [`DecorMode`] gutter/connector style.
    #[must_use]
    pub fn with_decor(mut self, decor: DecorMode) -> Self {
        self.decor = decor;
        self
    }

    /// Controls whether long untouched interior regions of multi-line spans
    /// are automatically folded.
    #[must_use]
    pub fn with_fold(mut self, fold: bool) -> Self {
        self.fold = fold;
        self
    }

    /// Locks line wrapping to an explicit column width.
    #[must_use]
    pub fn with_term_width(mut self, term_width: usize) -> Self {
        self.term_width = Some(term_width);
        self
    }

    /// Binds this configuration to `source_map`, returning a [`Renderer`].
    #[must_use]
    pub fn renderer(self, source_map: &SourceMap) -> Renderer<'_> {
        Renderer::new(source_map, self)
    }

    fn into_annotate_renderer(self) -> annotate_snippets::Renderer {
        let mut renderer: annotate_snippets::Renderer = self.color.into_renderer();
        renderer = renderer.decor_style(self.decor.into_style());
        if let Some(term_width) = self.term_width {
            renderer.term_width(term_width)
        } else {
            renderer
        }
    }
}

/// Renders [`Diagnostic`]s and [`DiagBag`]s against an immutable [`SourceMap`].
///
/// Pre-builds the underlying `annotate-snippets` renderer once so batch
/// rendering via [`Renderer::render_bag`] reuses the configuration across
/// every report.
pub struct Renderer<'a> {
    source_map: &'a SourceMap,
    inner: annotate_snippets::Renderer,
    fold: bool,
}

impl<'a> Renderer<'a> {
    /// Constructs a [`Renderer`] bound to `source_map` using `config`.
    #[must_use]
    pub fn new(source_map: &'a SourceMap, config: RenderConfig) -> Self {
        Self {
            source_map,
            fold: config.fold,
            inner: config.into_annotate_renderer(),
        }
    }

    /// Renders `bag` and writes it with a trailing newline to `out`.
    ///
    /// Writes nothing if `bag` produces an empty report (no diagnostics and no
    /// recorded errors).
    ///
    /// # Errors
    ///
    /// Returns any [`io::Error`] produced while writing to `out`.
    pub fn write_bag(&self, bag: &DiagBag, out: &mut impl io::Write) -> io::Result<()> {
        let rendered = self.render_bag(bag);
        if rendered.is_empty() {
            Ok(())
        } else {
            writeln!(out, "{rendered}")
        }
    }

    /// Renders every [`Diagnostic`] in `bag` in its current order, separated
    /// by blank lines, followed by a summary footer when errors or warnings
    /// were recorded.
    ///
    /// Call [`DiagBag::sort`] beforehand if deterministic source-order output
    /// is desired. Returns an empty string when `bag` is empty and has no
    /// recorded errors.
    #[must_use]
    pub fn render_bag(&self, bag: &DiagBag) -> String {
        if bag.is_empty() && !bag.has_errors() {
            return String::new();
        }

        let mut rendered_diags = Vec::with_capacity(bag.len() + 1);
        rendered_diags.extend(bag.iter().map(|diag| self.render_diagnostic(diag)));

        if let Some(summary) = self.render_summary(bag) {
            rendered_diags.push(summary);
        }

        rendered_diags.join("\n\n")
    }

    /// Formats the trailing error/warning summary group, or returns `None` for
    /// bags that contain only [`Severity::Note`] entries.
    fn render_summary(&self, bag: &DiagBag) -> Option<String> {
        let errors = bag.error_count();
        let warnings = bag.warning_count();
        let suppressed = bag.suppressed_events();

        if !bag.has_errors() && warnings == 0 {
            return None;
        }

        let mut group = if bag.has_errors() {
            let mut msg = if errors > 0 {
                format!("aborting due to {errors} previous error{}", plural(errors))
            } else {
                format!(
                    "aborting due to {suppressed} suppressed error{}",
                    plural(suppressed)
                )
            };
            if warnings > 0 {
                let _ = write!(msg, "; {warnings} warning{} emitted", plural(warnings));
            }
            Group::with_title(Level::ERROR.primary_title(msg))
        } else {
            Group::with_title(
                Level::WARNING
                    .primary_title(format!("{warnings} warning{} emitted", plural(warnings))),
            )
        };

        if errors > 0 && suppressed > 0 {
            group = group.element(Level::NOTE.message(format!(
                "{suppressed} additional error{} suppressed",
                plural(suppressed),
            )));
        }

        Some(self.inner.render(&[group]))
    }

    /// Renders a single [`Diagnostic`] into a formatted multi-group report.
    ///
    /// The primary group contains the title (with optional diagnostic code),
    /// per-file coalesced source snippets (primary file first), source-less
    /// origin fallbacks (such as `#include`d headers), trailing notes, and
    /// plain help messages. Each [`Suggestion`] is emitted as a separate
    /// secondary `help` group with diff-style patches.
    #[must_use]
    pub fn render_diagnostic(&self, diag: &Diagnostic) -> String {
        let severity = diag.severity();
        let mut title = severity.level().primary_title(diag.message());
        if let Some(code) = diag.code() {
            title = title.id(code.as_str());
        }

        let label_elems = self.resolve_labels(diag.labels(), diag.primary_location());
        let note_elements = diag.notes().iter().map(|note| Level::NOTE.message(note));
        let help_elements = diag.helps().iter().map(|help| Level::HELP.message(help));

        let group = Group::with_title(title)
            .elements(label_elems)
            .elements(note_elements)
            .elements(help_elements);

        let mut report = Vec::with_capacity(1 + diag.suggestions().len());
        report.push(group);
        report.extend(
            diag.suggestions()
                .iter()
                .map(|sugg| self.resolve_suggestion(sugg)),
        );

        self.inner.render(&report)
    }

    /// Builds a secondary `HELP` group for `suggestion`, grouping edits by
    /// file in first-seen order.
    fn resolve_suggestion<'b>(&'b self, suggestion: &'b Suggestion) -> Group<'b> {
        let mut grouped = Vec::new();
        for fix in suggestion.fixes() {
            push_grouped(&mut grouped, fix.span().file_id(), fix);
        }

        Level::HELP.secondary_title(suggestion.message()).elements(
            grouped
                .into_iter()
                .filter_map(|(id, mut fixes)| self.build_patch_snippet(id, &mut fixes)),
        )
    }

    /// Validates and constructs a patch [`Snippet`] for all edits targeting
    /// `id`.
    ///
    /// Returns `None` if the target buffer is empty, or (in release builds) if
    /// any edit falls outside valid UTF-8 boundaries or overlaps another edit.
    /// Malformed ranges and overlaps trigger `debug_assert!` in debug builds.
    fn build_patch_snippet<'b>(
        &'b self,
        id: FileId,
        fixes: &mut [&'b FixEdit],
    ) -> Option<Snippet<'b, Patch<'b>>> {
        let source_file = self.source_map.file(id);
        let src = source_file.src();

        if src.is_empty() {
            return None;
        }

        for fix in &*fixes {
            let range = fix.span().range();
            let is_good_range = range.end <= src.len()
                && src.is_char_boundary(range.start)
                && src.is_char_boundary(range.end);

            debug_assert!(is_good_range);
            if !is_good_range {
                return None;
            }
        }

        fixes.sort_by_key(|fix| (fix.span().start(), fix.span().end()));
        for w in fixes.windows(2) {
            let prev = w[0];
            let curr = w[1];
            let overlaps = prev.span().end() > curr.span().start() || prev.span() == curr.span();
            debug_assert!(!overlaps);
            if overlaps {
                return None;
            }
        }

        Some(
            Snippet::source(src)
                .path(source_file.display_path().to_string_lossy())
                .patches(
                    fixes
                        .iter()
                        .map(|fix| Patch::new(fix.span().range(), fix.replacement())),
                )
                .fold(self.fold),
        )
    }

    /// Resolves and coalesces all [`Label`]s onto one [`Snippet`] per file
    /// (rotating the primary file to index `0` while preserving secondary file
    /// order), followed by any source-less [`Origin`] fallbacks and their
    /// attached note messages.
    fn resolve_labels<'b>(
        &'b self,
        labels: &'b [Label],
        primary_location: Option<DiagLocation>,
    ) -> Vec<Element<'b>> {
        let mut snippets: Vec<(FileId, Vec<Annotation<'_>>)> = Vec::new();
        let mut origins: Vec<Element<'_>> = Vec::new();
        for label in labels {
            match self.resolve_label(label) {
                ResolvedLabel::Snippet(file_id, annotation) => {
                    push_grouped(&mut snippets, file_id, annotation);
                }
                ResolvedLabel::Origin(origin, message) => {
                    origins.push(origin.into());
                    if !message.is_empty() {
                        origins.push(Level::NOTE.message(message).into());
                    }
                }
            }
        }

        if let Some(id) = primary_location
            .as_ref()
            .and_then(DiagLocation::crust_file_id)
            && let Some(primary_idx) = snippets.iter().position(|(file_id, _)| id == *file_id)
        {
            snippets[..=primary_idx].rotate_right(1);
        }

        snippets
            .into_iter()
            .map(|(id, annotations)| {
                let source_file = self.source_map.file(id);
                Snippet::source(source_file.src())
                    .path(source_file.display_path().to_string_lossy())
                    .fold(self.fold)
                    .annotations(annotations)
                    .into()
            })
            .chain(origins)
            .collect()
    }

    /// Resolves a single [`Label`] against [`SourceMap`].
    ///
    /// - Non-empty View A [`ByteSpan`]s and valid View B
    ///   [`SourceOrigin::CrustFile`] lines resolve to an annotated snippet.
    /// - Empty files, out-of-range / line `0` [`SourceOrigin::CrustFile`]
    ///   origins, and [`SourceOrigin::IncludedHeader`] origins degrade cleanly
    ///   to a source-less [`Origin`] without reading external headers from
    ///   disk.
    fn resolve_label<'b>(&'b self, label: &'b Label) -> ResolvedLabel<'b> {
        let message = label.message();
        let is_primary = label.is_primary();
        match label.location() {
            DiagLocation::ByteSpan(byte_span) => {
                let file_id = byte_span.file_id();
                let source_file = self.source_map.file(file_id);
                let src = source_file.src();

                if src.is_empty() {
                    return ResolvedLabel::Origin(
                        Self::origin_path(source_file.display_path(), 0),
                        message,
                    );
                }

                let annotation = Self::annotation(byte_span, src, message, is_primary);

                ResolvedLabel::Snippet(file_id, annotation)
            }
            DiagLocation::SourceOrigin(source_origin) => match source_origin {
                SourceOrigin::IncludedHeader { id, line } => {
                    let header = self.source_map.header(id);
                    ResolvedLabel::Origin(Self::origin_path(header.path(), line), message)
                }
                SourceOrigin::CrustFile { id: file_id, line } => {
                    let source_file = self.source_map.file(file_id);
                    let src = source_file.src();

                    if let Some(span) = self.source_map.line_span_content(file_id, line)
                        && !src.is_empty()
                    {
                        let annotation = Self::annotation(span, src, message, is_primary);

                        return ResolvedLabel::Snippet(file_id, annotation);
                    }

                    ResolvedLabel::Origin(
                        Self::origin_path(source_file.display_path(), line),
                        message,
                    )
                }
            },
        }
    }

    /// Builds a primary or context [`Annotation`] with defensive byte-boundary
    /// clamping, omitting the label string when `message` is empty.
    fn annotation<'b>(
        span: ByteSpan,
        src: &'b str,
        message: &'b str,
        is_primary: bool,
    ) -> Annotation<'b> {
        let annotation = if is_primary {
            AnnotationKind::Primary
        } else {
            AnnotationKind::Context
        }
        .span(clamp_to_char_boundaries(span, src));
        if message.is_empty() {
            annotation
        } else {
            annotation.label(message)
        }
    }

    /// Builds a source-less [`Origin`], attaching `.line(line)` only when
    /// `line > 0`.
    fn origin_path(path: &Path, line: u32) -> Origin<'_> {
        let origin = Origin::path(path.to_string_lossy());

        if line > 0 {
            origin.line(line as usize)
        } else {
            origin
        }
    }
}

enum ResolvedLabel<'c> {
    Snippet(FileId, Annotation<'c>),
    Origin(Origin<'c>, &'c str),
}

impl Severity {
    fn level(self) -> Level<'static> {
        match self {
            Self::Error => Level::ERROR,
            Self::Warning => Level::WARNING,
            Self::Note => Level::NOTE,
        }
    }
}

/// Appends `value` to the existing bucket for `key`, or creates a new bucket at
/// the end to preserve deterministic first-seen key order.
fn push_grouped<K: PartialEq, V>(groups: &mut Vec<(K, Vec<V>)>, key: K, value: V) {
    if let Some((_, group)) = groups.iter_mut().find(|(existing, _)| *existing == key) {
        group.push(value);
    } else {
        groups.push((key, vec![value]));
    }
}

/// Clamps `span` into `0..=src.len()` and snaps offsets outward to valid UTF-8
/// character boundaries so `annotate-snippets` never panics on invalid spans.
fn clamp_to_char_boundaries(span: ByteSpan, src: &str) -> Range<usize> {
    let len = src.len();
    let mut range = span.range();
    range.start = src.floor_char_boundary(range.start.min(len));
    range.end = src.ceil_char_boundary(range.end.min(len));

    range
}

fn plural(count: u32) -> &'static str {
    if count == 1 { "" } else { "s" }
}

#[cfg(test)]
mod tests {
    use insta::assert_snapshot;

    use crate::diag::code::{PatchCode, PreprocCode};

    use super::*;

    fn span_of(sm: &SourceMap, file: FileId, needle: &str) -> ByteSpan {
        let src = sm.file(file).src();
        let start = src
            .find(needle)
            .unwrap_or_else(|| panic!("needle {needle:?} not found in source"));
        ByteSpan::from_usize(file, start..start + needle.len())
    }

    fn point_before(sm: &SourceMap, file: FileId, needle: &str) -> ByteSpan {
        ByteSpan::point(file, span_of(sm, file, needle).start())
    }

    fn point_after(sm: &SourceMap, file: FileId, needle: &str) -> ByteSpan {
        ByteSpan::point(file, span_of(sm, file, needle).end())
    }

    fn eof_point(sm: &SourceMap, file: FileId) -> ByteSpan {
        let len = sm.file(file).src().len();
        ByteSpan::from_usize(file, len..len)
    }

    // -------------------------------------------------------------------------
    // Visual interface snapshots (insta)
    // -------------------------------------------------------------------------

    #[test]
    fn snapshot_standard_error_ascii() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual(
            "src/main.cr",
            "import \"utils.cr\"\nint main(void) { return 0; }\n",
        );

        let diag = Diagnostic::error("malformed `import` directive")
            .with_code(PreprocCode::MalformedImport)
            .with_primary(point_after(&sm, file, "\"utils.cr\""), "expected `;` here")
            .with_note("CRust `import` directives must terminate with a semicolon")
            .with_help("add `;` after the module path");

        let rendered = RenderConfig::plain().renderer(&sm).render_diagnostic(&diag);
        assert_snapshot!(rendered);
    }

    #[test]
    fn snapshot_standard_error_unicode() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual(
            "src/main.cr",
            "import \"utils.cr\"\nint main(void) { return 0; }\n",
        );

        let diag = Diagnostic::error("malformed `import` directive")
            .with_code(PreprocCode::MalformedImport)
            .with_primary(point_after(&sm, file, "\"utils.cr\""), "expected `;` here")
            .with_note("CRust `import` directives must terminate with a semicolon")
            .with_help("add `;` after the module path");

        let rendered = RenderConfig::plain()
            .with_decor(DecorMode::Unicode)
            .renderer(&sm)
            .render_diagnostic(&diag);
        assert_snapshot!(rendered);
    }

    #[test]
    fn snapshot_same_file_coalescing_and_unlabeled_warning() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual(
            "src/macro.cr",
            "#define TRY(x) (x)?\n\nint f(void) {\n    return TRY(get());\n}\n",
        );

        let coalesced = Diagnostic::error("CRust syntax expanded from a `#define` macro body")
            .with_code(PatchCode::CrustSyntaxInDefine)
            .with_primary(span_of(&sm, file, "TRY(get())"), "macro introduces `?`")
            .with_secondary(span_of(&sm, file, "(x)?"), "macro defined here");

        let unlabeled = Diagnostic::warning("unclosed `#pragma crust private` block")
            .with_code(PreprocCode::UnclosedCrustPragma)
            .with_primary_span(span_of(&sm, file, "#define TRY(x) (x)?"));

        let renderer = RenderConfig::plain().renderer(&sm);
        assert_snapshot!(format!(
            "{}\n\n{}",
            renderer.render_diagnostic(&coalesced),
            renderer.render_diagnostic(&unlabeled),
        ));
    }

    #[test]
    fn snapshot_multi_file_primary_rotation() {
        let mut sm = SourceMap::new();
        let types_cr = sm.add_virtual("src/types.cr", "static struct Secret { int k; };\n");
        let api_cr = sm.add_virtual("src/api.cr", "struct Secret* make_secret(void);\n");
        let main_cr = sm.add_virtual(
            "src/main.cr",
            "int main(void) { struct Secret* s = make_secret(); }\n",
        );

        // Add both secondary files before the primary file to verify `rotate_right(1)`
        // moves `main.cr` to index 0 while keeping `types.cr` ahead of `api.cr`.
        let diag = Diagnostic::error("private `static` type leaked across module boundary")
            .with_secondary(
                span_of(&sm, types_cr, "static struct Secret"),
                "declared private here",
            )
            .with_secondary(
                span_of(&sm, api_cr, "struct Secret*"),
                "exposed in public signature",
            )
            .with_primary(span_of(&sm, main_cr, "struct Secret* s"), "referenced here");

        let rendered = RenderConfig::plain().renderer(&sm).render_diagnostic(&diag);
        assert_snapshot!(rendered);
    }

    #[test]
    fn snapshot_suggestions_multi_edit_touching_and_alternatives() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual(
            "src/expr.cr",
            "int f(int ok) {\n    if ok return get_opt();\n    return 0;\n}\n",
        );

        let opt_span = span_of(&sm, file, "get_opt()");
        let diag = Diagnostic::error("invalid `if` branch and ambiguous generic call")
            .with_primary(
                span_of(&sm, file, "return get_opt();"),
                "expected braced block",
            )
            .with_suggestion(
                Suggestion::machine_applicable(
                    "wrap the branch body in braces",
                    point_before(&sm, file, "return get_opt();"),
                    "{ ",
                )
                .with_edit(point_after(&sm, file, "return get_opt();"), " }"),
            )
            .with_suggestion(
                Suggestion::with_placeholders(
                    "or add an explicit cast and turbofish",
                    ByteSpan::point(file, opt_span.start()),
                    "(int)",
                )
                .with_edit(opt_span, "get_opt::<int>()"),
            );

        let rendered = RenderConfig::plain().renderer(&sm).render_diagnostic(&diag);
        assert_snapshot!(rendered);
    }

    #[test]
    fn snapshot_utf8_multibyte_alignment() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual(
            "src/utf8.cr",
            "int x = 1; /* poznámka čau, ľščťž 🦀 */ int bad_ident = x;\n",
        );

        let diag = Diagnostic::error("unexpected identifier after UTF-8 comment")
            .with_primary(
                span_of(&sm, file, "bad_ident"),
                "aligned after diacritics & emoji",
            )
            .with_secondary(span_of(&sm, file, "ľščťž"), "diacritics span");

        let rendered = RenderConfig::plain().renderer(&sm).render_diagnostic(&diag);
        assert_snapshot!(rendered);
    }

    #[test]
    fn snapshot_folding_enabled() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual(
            "src/long.cr",
            "\
int compute(int x) {
    int a = x + 1;
    int b = a + 2;
    int c = b + 3;
    int d = c + 4;
    int e = d + 5;
    int f = e + 6;
    int g = f + 7;
    int h = g + 8;
    return h;
}
",
        );

        let diag = Diagnostic::error("mismatched types across function body")
            .with_primary(span_of(&sm, file, "int compute"), "returns `int` here")
            .with_secondary(span_of(&sm, file, "return h;"), "divergent return here");

        let rendered = RenderConfig::plain()
            .with_fold(true)
            .renderer(&sm)
            .render_diagnostic(&diag);
        assert_snapshot!(rendered);
    }

    #[test]
    fn snapshot_folding_disabled() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual(
            "src/long.cr",
            "\
int compute(int x) {
    int a = x + 1;
    int b = a + 2;
    int c = b + 3;
    int d = c + 4;
    int e = d + 5;
    int f = e + 6;
    int g = f + 7;
    int h = g + 8;
    return h;
}
",
        );

        let diag = Diagnostic::error("mismatched types across function body")
            .with_primary(span_of(&sm, file, "int compute"), "returns `int` here")
            .with_secondary(span_of(&sm, file, "return h;"), "divergent return here");

        let rendered = RenderConfig::plain()
            .with_fold(false)
            .renderer(&sm)
            .render_diagnostic(&diag);
        assert_snapshot!(rendered);
    }

    #[test]
    fn snapshot_dual_view_origins_and_spanless() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("src/main.cr", "int a = 1;\nint b = call();\n");
        let stdio = sm.resolve_linemarker(42, "/usr/include/stdio.h", true);
        let builtin = sm.resolve_linemarker(0, "<built-in>", false);

        let crust_line = Diagnostic::error("view B line-granular error").with_primary(
            SourceOrigin::CrustFile { id: file, line: 2 },
            "whole View A line highlighted",
        );

        let oob_origins = Diagnostic::error("out-of-range View B origins")
            .with_primary(
                SourceOrigin::CrustFile { id: file, line: 0 },
                "line 0 fallback",
            )
            .with_secondary(
                SourceOrigin::CrustFile { id: file, line: 99 },
                "past-EOF fallback",
            );

        let header_origins = Diagnostic::error("conflicting declaration with header")
            .with_primary(span_of(&sm, file, "call()"), "incompatible call")
            .with_secondary(stdio, "previously declared in system header")
            .with_secondary(builtin, "compiler built-in origin");

        let spanless = Diagnostic::error("circular module import detected")
            .with_code(PreprocCode::MalformedImport)
            .with_note("cycle: `a.cr` -> `b.cr` -> `a.cr`")
            .with_help("extract shared types into a third module");

        let renderer = RenderConfig::plain().renderer(&sm);
        assert_snapshot!(format!(
            "{}\n\n{}\n\n{}\n\n{}",
            renderer.render_diagnostic(&crust_line),
            renderer.render_diagnostic(&oob_origins),
            renderer.render_diagnostic(&header_origins),
            renderer.render_diagnostic(&spanless),
        ));
    }

    #[test]
    fn snapshot_boundary_spans() {
        let mut sm = SourceMap::new();
        let no_nl = sm.add_virtual("src/no_nl.cr", "int x = 1");
        let with_nl = sm.add_virtual("src/with_nl.cr", "int x = 1\n");
        let empty = sm.add_virtual("src/empty.cr", "");

        let d_no_nl = Diagnostic::error("expected `;` at EOF (no newline)")
            .with_primary(eof_point(&sm, no_nl), "expected `;`");
        let d_with_nl = Diagnostic::error("expected `;` at EOF (after newline)")
            .with_primary(eof_point(&sm, with_nl), "expected `;`");
        let d_empty = Diagnostic::error("empty translation unit")
            .with_primary(ByteSpan::point(empty, 0), "file is empty");

        let renderer = RenderConfig::plain().renderer(&sm);
        assert_snapshot!(format!(
            "{}\n\n{}\n\n{}",
            renderer.render_diagnostic(&d_no_nl),
            renderer.render_diagnostic(&d_with_nl),
            renderer.render_diagnostic(&d_empty),
        ));
    }

    #[test]
    fn snapshot_bag_summaries_warnings_mixed_zero_cap_and_notes() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("src/a.cr", "int a = 1;\nint b = 2;\n");
        let renderer = RenderConfig::plain().renderer(&sm);

        // 1. Single warning (singular wording).
        let mut warn_one = DiagBag::new();
        warn_one.emit(Diagnostic::warning("unused `a`").with_primary(span_of(&sm, file, "a"), ""));

        // 2. Multiple warnings (plural wording).
        let mut warn_two = DiagBag::new();
        warn_two.emit(Diagnostic::warning("unused `a`").with_primary(span_of(&sm, file, "a"), ""));
        warn_two.emit(Diagnostic::warning("unused `b`").with_primary(span_of(&sm, file, "b"), ""));

        // 3. Sorted mixed bag with cap + suppressed errors.
        let mut mixed = DiagBag::with_error_cap(2);
        mixed.emit(Diagnostic::error("second error").with_primary(span_of(&sm, file, "b"), "here"));
        mixed.emit(Diagnostic::error("first error").with_primary(span_of(&sm, file, "a"), "here"));
        mixed.emit(Diagnostic::warning("minor warning").with_primary(span_of(&sm, file, "b"), ""));
        mixed.emit(Diagnostic::error("suppressed 1"));
        mixed.emit(Diagnostic::error("suppressed 2"));
        mixed.sort(&sm);

        // 4. Zero-cap bag with suppressed errors only.
        let mut zero_cap = DiagBag::with_error_cap(0);
        zero_cap.emit(Diagnostic::error("hidden 1"));

        // 5. Notes-only bag omits summary footer.
        let mut notes_only = DiagBag::new();
        notes_only.emit(Diagnostic::note("informational only"));

        assert_snapshot!(format!(
            "=== warn_one ===\n{}\n\n=== warn_two ===\n{}\n\n=== mixed ===\n{}\n\n=== zero_cap ===\n{}\n\n=== notes_only ===\n{}",
            renderer.render_bag(&warn_one),
            renderer.render_bag(&warn_two),
            renderer.render_bag(&mixed),
            renderer.render_bag(&zero_cap),
            renderer.render_bag(&notes_only),
        ));
    }

    // -------------------------------------------------------------------------
    // Behavioral & invariant unit tests
    // -------------------------------------------------------------------------

    #[test]
    fn color_mode_plain_has_no_ansi_and_styled_emits_ansi() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("a.cr", "int x;\n");
        let diag = Diagnostic::error("bad decl").with_primary(ByteSpan::new(file, 0..3), "here");

        let plain = RenderConfig::plain()
            .with_color(ColorMode::Plain)
            .renderer(&sm)
            .render_diagnostic(&diag);
        let styled = RenderConfig::plain()
            .with_color(ColorMode::Styled)
            .renderer(&sm)
            .render_diagnostic(&diag);

        assert!(!plain.contains("\x1b["));
        assert!(styled.contains("\x1b["));
    }

    #[test]
    fn empty_bag_renders_empty_and_writes_nothing() {
        let sm = SourceMap::new();
        let bag = DiagBag::new();
        let renderer = RenderConfig::plain().renderer(&sm);

        assert_eq!(renderer.render_bag(&bag), "");

        let mut buf = Vec::new();
        renderer.write_bag(&bag, &mut buf).unwrap();
        assert_eq!(buf, [] as [u8; 0]);
    }

    #[allow(clippy::similar_names)]
    #[test]
    fn write_bag_appends_single_trailing_newline() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("a.cr", "int x;\n");
        let mut bag = DiagBag::new();
        bag.emit(Diagnostic::error("bad decl").with_primary(ByteSpan::new(file, 0..3), "here"));

        let renderer = RenderConfig::plain().renderer(&sm);
        let rendered = renderer.render_bag(&bag);

        let mut buf = Vec::new();
        renderer.write_bag(&bag, &mut buf).unwrap();
        let written = String::from_utf8(buf).unwrap();

        assert_eq!(written, format!("{rendered}\n"));
    }

    #[test]
    fn clamp_to_char_boundaries_handles_utf8_and_oob() {
        let mut sm = SourceMap::new();
        // Byte layout: '/' (0), '/' (1), ' ' (2), 'č' (3..5), '🦀' (5..9), 'a' (9)
        let src = "// č🦀a";
        let file = sm.add_virtual("utf8.cr", src);
        let empty = sm.add_virtual("empty.cr", "");

        // Valid range passes through unchanged.
        assert_eq!(
            clamp_to_char_boundaries(ByteSpan::new(file, 3..9), src),
            3..9
        );

        // Mid-2-byte and mid-4-byte boundaries snap outward to valid UTF-8 boundaries.
        let mid_c = clamp_to_char_boundaries(ByteSpan::new(file, 4..6), src);
        assert_eq!(mid_c, 3..9);
        assert_eq!(&src[mid_c], "č🦀");

        // Point span landing inside a multi-byte scalar expands safely to that scalar.
        let mid_crab_point = clamp_to_char_boundaries(ByteSpan::point(file, 7), src);
        assert_eq!(mid_crab_point, 5..9);
        assert_eq!(&src[mid_crab_point], "🦀");

        // Offsets past EOF clamp cleanly to `src.len()`.
        assert_eq!(
            clamp_to_char_boundaries(ByteSpan::new(file, 99..120), src),
            src.len()..src.len()
        );
        assert_eq!(
            clamp_to_char_boundaries(ByteSpan::new(file, 4..99), src),
            3..src.len()
        );

        // Empty file clamps to `0..0`.
        assert_eq!(
            clamp_to_char_boundaries(ByteSpan::new(empty, 0..10), ""),
            0..0
        );
    }

    #[test]
    fn suggestion_on_empty_file_degrades_gracefully() {
        let mut sm = SourceMap::new();
        let empty = sm.add_virtual("empty.cr", "");

        let diag = Diagnostic::error("empty file").with_suggestion(Suggestion::machine_applicable(
            "insert entry point",
            ByteSpan::point(empty, 0),
            "int main(void) {}",
        ));

        let rendered = RenderConfig::plain().renderer(&sm).render_diagnostic(&diag);
        assert!(rendered.contains("empty file"));
        assert!(rendered.contains("insert entry point"));
    }

    #[test]
    #[cfg(debug_assertions)]
    #[allow(clippy::should_panic_without_expect)]
    #[should_panic]
    fn patch_overlapping_edits_panics_in_debug() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("a.cr", "int alpha = 1;\n");

        let diag = Diagnostic::error("bad").with_suggestion(
            Suggestion::machine_applicable("fix", ByteSpan::new(file, 0..6), "long")
                .with_edit(ByteSpan::new(file, 4..9), "beta"),
        );

        let _ = RenderConfig::plain().renderer(&sm).render_diagnostic(&diag);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[allow(clippy::should_panic_without_expect)]
    #[should_panic]
    fn patch_duplicate_point_edits_panics_in_debug() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("a.cr", "int x = 1;\n");

        let diag = Diagnostic::error("bad").with_suggestion(
            Suggestion::machine_applicable("fix", ByteSpan::point(file, 4), "a")
                .with_edit(ByteSpan::point(file, 4), "b"),
        );

        let _ = RenderConfig::plain().renderer(&sm).render_diagnostic(&diag);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[allow(clippy::should_panic_without_expect)]
    #[should_panic]
    fn patch_oob_span_panics_in_debug() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("a.cr", "int x;\n");

        let diag = Diagnostic::error("bad").with_suggestion(Suggestion::machine_applicable(
            "fix",
            ByteSpan::new(file, 0..999),
            "y",
        ));

        let _ = RenderConfig::plain().renderer(&sm).render_diagnostic(&diag);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[allow(clippy::should_panic_without_expect)]
    #[should_panic]
    fn patch_mid_utf8_span_panics_in_debug() {
        let mut sm = SourceMap::new();
        // 'č' occupies bytes 3..5
        let file = sm.add_virtual("a.cr", "// čau\n");

        let diag = Diagnostic::error("bad").with_suggestion(Suggestion::machine_applicable(
            "fix",
            ByteSpan::new(file, 4..6),
            "x",
        ));

        let _ = RenderConfig::plain().renderer(&sm).render_diagnostic(&diag);
    }

    #[test]
    #[cfg(not(debug_assertions))]
    fn patch_invalid_edits_degrade_gracefully_in_release() {
        let mut sm = SourceMap::new();
        let file = sm.add_virtual("a.cr", "int alpha = 1;\n");

        let diag = Diagnostic::error("bad").with_suggestion(
            Suggestion::machine_applicable("fix", ByteSpan::new(file, 0..6), "long")
                .with_edit(ByteSpan::new(file, 4..9), "beta"),
        );

        let rendered = RenderConfig::plain().renderer(&sm).render_diagnostic(&diag);
        assert!(rendered.contains("bad"));
        assert!(rendered.contains("fix"));
    }
}
