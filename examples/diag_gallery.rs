use crust::{
    ctx::{ByteSpan, FileId, SourceMap, SourceOrigin},
    diag::{
        DiagBag, Diagnostic, RenderConfig,
        code::{PatchCode, PreprocCode},
        diagnostic::Suggestion,
        render::{ColorMode, DecorMode},
    },
};

#[allow(clippy::too_many_lines)]
fn main() {
    let mut sm = SourceMap::new();

    let main_cr = sm.add_virtual(
        "src/main.cr",
        "\
import \"utils.cr\"

#define TRY_WRAP(x) (x)?

int main(void) {
    struct Secret* s = make_secret();
    if ok return 1;
    // poznámka čau, ľščťž 🦀
    int val = TRY_WRAP(get_opt());
    return val;
}
",
    );

    let utils_cr = sm.add_virtual(
        "src/utils.cr",
        "\
static struct Secret {
    int key;
};

struct Secret* make_secret(void) {
    return 0;
}
",
    );

    let long_cr = sm.add_virtual(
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
    int i = h + 9;
    return i;
}
",
    );

    let no_trailing_nl = sm.add_virtual("src/no_nl.cr", "int broken = 1");
    let with_trailing_nl = sm.add_virtual("src/with_nl.cr", "int broken = 1\n");
    let empty_cr = sm.add_virtual("src/empty.cr", "");

    let stdio_origin = sm.resolve_linemarker(42, "/usr/include/stdio.h", true);
    let builtin_origin = sm.resolve_linemarker(0, "<built-in>", false);

    let utf8_cr = sm.add_virtual(
        "src/utf8.cr",
        "int x = 1; /* poznámka čau, ľščťž 🦀 */ int bad_ident = x;\n",
    );

    let styled = RenderConfig::new().renderer(&sm);
    let plain_ascii = RenderConfig::plain().renderer(&sm);
    let styled_unfolded = RenderConfig::new().with_fold(false).renderer(&sm);

    // -------------------------------------------------------------------------
    section("1. Standard error: Styled Unicode vs. Plain ASCII");
    let d1 = Diagnostic::error("malformed `import` directive")
        .with_code(PreprocCode::MalformedImport)
        .with_primary(
            point_after(&sm, main_cr, "\"utils.cr\""),
            "expected `;` here",
        )
        .with_note("CRust `import` directives must terminate with a semicolon")
        .with_help("add `;` after the module path");

    println!("[Styled + Unicode]\n{}\n", styled.render_diagnostic(&d1));
    println!("[Plain + ASCII]\n{}", plain_ascii.render_diagnostic(&d1));

    // -------------------------------------------------------------------------
    section("2. Same-file coalesced labels + unlabeled primary highlight");
    let d2 = Diagnostic::error("CRust syntax expanded from a `#define` macro body")
        .with_code(PatchCode::CrustSyntaxInDefine)
        .with_primary(
            span_of(&sm, main_cr, "TRY_WRAP(get_opt())"),
            "macro invocation introduces `?` operator",
        )
        .with_secondary(span_of(&sm, main_cr, "(x)?"), "macro defined here");

    let d2_unlabeled = Diagnostic::warning("unclosed `#pragma crust private` block")
        .with_code(PreprocCode::UnclosedCrustPragma)
        .with_primary_span(span_of(&sm, main_cr, "#define TRY_WRAP(x) (x)?"));

    println!("{}\n", styled.render_diagnostic(&d2));
    println!("{}", styled.render_diagnostic(&d2_unlabeled));

    // -------------------------------------------------------------------------
    section("3. Multi-file cross-reference (secondary added BEFORE primary)");
    let d3 = Diagnostic::error("private `static` type leaked in public signature")
        .with_secondary(
            span_of(&sm, utils_cr, "static struct Secret"),
            "private type declared here",
        )
        .with_primary(
            span_of(&sm, main_cr, "struct Secret* s"),
            "referenced in `main.cr`",
        )
        .with_secondary(
            span_of(&sm, utils_cr, "struct Secret* make_secret(void)"),
            "exposed publicly by this function",
        );

    println!("{}", styled.render_diagnostic(&d3));

    // -------------------------------------------------------------------------
    section("4. Structured diff suggestions (insert, multi-edit, alternatives, touching)");
    let d4_insert = Diagnostic::error("missing semicolon after `import`")
        .with_code(PreprocCode::MalformedImport)
        .with_primary(point_after(&sm, main_cr, "\"utils.cr\""), "expected `;`")
        .with_suggestion(Suggestion::machine_applicable(
            "add the missing semicolon",
            point_after(&sm, main_cr, "\"utils.cr\""),
            ";",
        ));

    let d4_multi = Diagnostic::error("`if` expression branch must be enclosed in braces")
        .with_primary(
            span_of(&sm, main_cr, "return 1;"),
            "expected `{ ... }` block",
        )
        .with_suggestion(
            Suggestion::machine_applicable(
                "wrap the branch body in braces",
                point_before(&sm, main_cr, "return 1;"),
                "{ ",
            )
            .with_edit(point_after(&sm, main_cr, "return 1;"), " }"),
        )
        .with_suggestion(Suggestion::with_placeholders(
            "or convert to an explicit typed statement",
            span_of(&sm, main_cr, "if ok return 1;"),
            "if (ok) { return 1; }",
        ));

    // Touching edits: point insertion immediately before a replacement span.
    let val_span = span_of(&sm, main_cr, "get_opt()");
    let d4_touching = Diagnostic::error("cannot deduce generic type argument")
        .with_primary(val_span, "type argument `T` cannot be inferred")
        .with_suggestion(
            Suggestion::with_placeholders(
                "add explicit cast and turbofish",
                ByteSpan::point(main_cr, val_span.start()),
                "(int)",
            )
            .with_edit(val_span, "get_opt::<int>()"),
        );

    println!("{}\n", styled.render_diagnostic(&d4_insert));
    println!("{}\n", styled.render_diagnostic(&d4_multi));
    println!("{}", styled.render_diagnostic(&d4_touching));

    // -------------------------------------------------------------------------
    section("5. Multi-byte UTF-8 alignment (Slovak diacritics + emoji)");
    let d5 = Diagnostic::error("unexpected identifier after UTF-8 comment")
        .with_primary(
            span_of(&sm, utf8_cr, "bad_ident"),
            "caret should align exactly under `bad_ident`",
        )
        .with_secondary(span_of(&sm, utf8_cr, "ľščťž"), "diacritics span");

    println!("{}", styled.render_diagnostic(&d5));

    // -------------------------------------------------------------------------
    section("6. Long multi-line span (fold = true vs. fold = false)");
    let d6 = Diagnostic::error("mismatched types across function body")
        .with_primary(span_of(&sm, long_cr, "int compute"), "returns `int` here")
        .with_secondary(span_of(&sm, long_cr, "return i;"), "divergent return here");

    println!("[fold = true]\n{}\n", styled.render_diagnostic(&d6));
    println!("[fold = false]\n{}", styled_unfolded.render_diagnostic(&d6));

    // -------------------------------------------------------------------------
    section("7. Dual-View fallbacks (SourceOrigin & spanless)");
    let d7_crust_line = Diagnostic::error("view B line-granular error").with_primary(
        SourceOrigin::CrustFile {
            id: main_cr,
            line: 6,
        },
        "whole View A line highlighted",
    );

    let d7_oob = Diagnostic::error("out-of-range and line-0 CrustFile origins")
        .with_primary(
            SourceOrigin::CrustFile {
                id: main_cr,
                line: 0,
            },
            "line 0 fallback note",
        )
        .with_secondary(
            SourceOrigin::CrustFile {
                id: main_cr,
                line: 999,
            },
            "past-EOF line fallback note",
        );

    let d7_header = Diagnostic::error("conflicting declaration with system header")
        .with_primary(
            span_of(&sm, main_cr, "make_secret()"),
            "incompatible call in CRust source",
        )
        .with_secondary(stdio_origin, "previously declared in system header")
        .with_secondary(builtin_origin, "compiler built-in origin (line 0)");

    let d7_spanless = Diagnostic::error("circular module import detected")
        .with_code(PreprocCode::MalformedImport)
        .with_note("import cycle: `a.cr` -> `b.cr` -> `a.cr`")
        .with_help("extract shared types into a third module");

    println!("{}\n", styled.render_diagnostic(&d7_crust_line));
    println!("{}\n", styled.render_diagnostic(&d7_oob));
    println!("{}\n", styled.render_diagnostic(&d7_header));
    println!("{}", styled.render_diagnostic(&d7_spanless));

    // -------------------------------------------------------------------------
    section("8. Boundary spans (mid-line point, EOF with/without newline, empty file)");
    let eof_no_nl = ByteSpan::point(
        no_trailing_nl,
        sm.file(no_trailing_nl).src().len().try_into().unwrap(),
    );
    let eof_with_nl = ByteSpan::point(
        with_trailing_nl,
        sm.file(with_trailing_nl).src().len().try_into().unwrap(),
    );

    let d8_no_nl = Diagnostic::error("expected `;` at EOF (no trailing newline)")
        .with_primary(eof_no_nl, "expected `;`");
    let d8_with_nl = Diagnostic::error("expected `;` at EOF (after trailing newline)")
        .with_primary(eof_with_nl, "expected `;`");
    let d8_empty = Diagnostic::error("empty translation unit")
        .with_primary(ByteSpan::point(empty_cr, 0), "file is empty");

    println!("{}\n", styled.render_diagnostic(&d8_no_nl));
    println!("{}\n", styled.render_diagnostic(&d8_with_nl));
    println!("{}", styled.render_diagnostic(&d8_empty));

    // -------------------------------------------------------------------------
    section("9. DiagBag batch rendering & summary footers");
    let mut warn_bag = DiagBag::new();
    warn_bag.emit(
        Diagnostic::warning("unused variable `a`")
            .with_primary(span_of(&sm, long_cr, "int a"), "never read"),
    );
    println!("[Warnings only (1)]\n{}\n", styled.render_bag(&warn_bag));

    let mut mixed_bag = DiagBag::with_error_cap(2);
    mixed_bag.emit(d3);
    mixed_bag.emit(d1);
    mixed_bag.emit(
        Diagnostic::warning("unused helper")
            .with_primary(span_of(&sm, utils_cr, "make_secret"), "never called"),
    );
    mixed_bag.emit(Diagnostic::error("third error (should be suppressed)"));
    mixed_bag.emit(Diagnostic::error("fourth error (should be suppressed)"));
    mixed_bag.sort(&sm);
    println!(
        "[Sorted mixed bag with cap = 2]\n{}\n",
        styled.render_bag(&mixed_bag)
    );

    let mut zero_cap_bag = DiagBag::with_error_cap(0);
    zero_cap_bag.emit(Diagnostic::error("hidden error 1"));
    zero_cap_bag.emit(Diagnostic::error("hidden error 2"));
    println!(
        "[Zero-cap bag]\n{}\n",
        RenderConfig::new()
            .with_color(ColorMode::Styled)
            .with_decor(DecorMode::Unicode)
            .renderer(&sm)
            .render_bag(&zero_cap_bag)
    );
}

fn section(title: &str) {
    println!("\n================================================================================");
    println!("  {title}");
    println!("================================================================================\n");
}

fn span_of(sm: &SourceMap, file: FileId, needle: &str) -> ByteSpan {
    let src = sm.file(file).src();
    let start = src
        .find(needle)
        .unwrap_or_else(|| panic!("needle {needle:?} not found"));
    ByteSpan::from_usize(file, start..start + needle.len())
}

fn point_before(sm: &SourceMap, file: FileId, needle: &str) -> ByteSpan {
    ByteSpan::point(file, span_of(sm, file, needle).start())
}

fn point_after(sm: &SourceMap, file: FileId, needle: &str) -> ByteSpan {
    ByteSpan::point(file, span_of(sm, file, needle).end())
}
