//! Lexical analyzer for C-style source code using the [Chumsky parsing library][chumsky].
//!
//! This module provides a set of parsers designed to transform a raw string slice into
//! a stream of tokens ([`Token`]). It (mostly) follows the C17 standard's definitions for lexical
//! elements, including:
//! * Identifiers and Keywords
//! * Constants (Integer, Floating-point, and Character)
//! * String Literals
//! * Punctuators (Operators and delimiters)
//! * Preprocessor line directives
//!
//! The main entry point is the [`lexer`] function, which combines these sub-parsers
//! with automatic whitespace and comment handling, providing robust error recovery
//! to allow the parser to continue after encountering lexical errors.

use chumsky::{
    IterParser, Parser,
    error::Rich,
    extra,
    prelude::{any, choice, end, just, none_of, one_of, skip_then_retry_until},
    text,
};
use std::str::FromStr;

use crate::token::*;

/// Parser for C-style identifiers returning the [`Token::Identifier`] and [`Token::Keyword`] tokens
///
/// Function that declares a parser working on `&str`-type input and returning a [`Token`].
/// It is essentially a wrapper around [`text::ascii::ident()`] that also handles keywords
/// as defined in the [`KeywordType`] enum. It also has a label - "identifier".
///
/// # Examples
///
/// ```
/// # use crust::token::{Token, KeywordType};
/// # use crust::lexer::identifier;
/// # use chumsky::Parser;
/// assert_eq!(identifier().parse("this_is_an_identifier").into_output(), Some(Token::Identifier("this_is_an_identifier")));
/// assert_eq!(identifier().parse("while").into_output(), Some(Token::Keyword(KeywordType::While)));
/// assert!(identifier().parse("8_invalid_identifier").has_errors());
/// ```
pub fn identifier<'src>()
-> impl Parser<'src, &'src str, Token<'src>, extra::Err<Rich<'src, char, Span>>> {
    text::ascii::ident()
        .map(|ident: &str| match ident.parse::<KeywordType>() {
            Ok(keyword) => Token::Keyword(keyword),
            _ => Token::Identifier(ident),
        })
        .labelled("identifier")
}

/// Parser for C-style escape sequences returning the `u8` value represented by the sequence
///
/// It matches these kinds of escape sequences (should correspond to the C17 definition):
/// * simple escape sequences:
///   * `\'` `\"` `\?` `\\` `\a` `\b` `\f` `\n` `\r` `\t` `\v`
/// * hexadecimal escape sequence:
///   * `\xXX`, where `XX` is a sequence of hexadecimal digits parsable into `u8`
/// * octal escape sequence:
///   * `\000`, where `000` is a sequence of 1 to 3 octal digits parsable into `u8`
///
/// # Errors
///
/// This parser can emit an error of type [`extra::Err<Rich<>>`] in these cases:
/// * The hexadecimal or octal escape sequence cannot be parsed into a `u8`
/// * There is a backslash character (`\`) followed by something not interpretable as an escape
///   sequence
///
/// # Examples
///
/// ```
/// # use crust::lexer::escape_sequence;
/// # use chumsky::Parser;
/// assert_eq!(escape_sequence().parse(r"\n").into_output(), Some(b'\n'));
/// assert_eq!(escape_sequence().parse(r"\xAb").into_output(), Some(0xAB));
/// assert_eq!(escape_sequence().parse(r"\42").into_output(), Some(0o42));
/// assert!(escape_sequence().parse(r"\ ").has_errors());
/// ```
pub fn escape_sequence<'src>()
-> impl Parser<'src, &'src str, u8, extra::Err<Rich<'src, char, Span>>> {
    let simple_escape_sequence = one_of("'\"?\\abfnrtv")
        .map(|c| match c {
            'a' => 0x07,
            'b' => 0x08,
            'f' => 0x0C,
            'n' => b'\n',
            'r' => b'\r',
            't' => b'\t',
            'v' => 0x0b,
            _ => c as u8,
        })
        .labelled("simple escape sequence");

    let hexadecimal_escape_sequence = just('x')
        .ignore_then(text::digits(16).to_slice())
        .validate(|s, e, emitter| {
            u8::from_str_radix(s, 16).unwrap_or_else(|err| {
                emitter.emit(Rich::custom(
                    e.span(),
                    format!("Invalid hexadecimal escape sequence '{}': {}", s, err),
                ));
                0
            })
        })
        .labelled("hexadecimal escape sequence");

    let octal_escape_sequence = one_of('0'..'7')
        .repeated()
        .at_least(1)
        .at_most(3)
        .to_slice()
        .validate(|s, e, emitter| {
            u8::from_str_radix(s, 8).unwrap_or_else(|err| {
                emitter.emit(Rich::custom(
                    e.span(),
                    format!("Invalid octal escape sequence '{}': {}", s, err),
                ));
                0
            })
        })
        .labelled("octal escape sequence");

    just('\\')
        .ignore_then(choice((
            simple_escape_sequence,
            hexadecimal_escape_sequence,
            octal_escape_sequence,
            any().validate(|c, e, emitter| {
                emitter.emit(Rich::custom(
                    e.span(),
                    format!("Unknown escape sequence '\\{}'", c),
                ));
                c as u8 // Return the literal char as a fallback
            }),
        )))
        .labelled("escape sequence")
}

/// Parser for C-style character constants returning the corresponding [`Token::Constant`]
///
/// It matches **single-character** constants defined in the following way:
/// * it can begin with an optional prefix - `L`, `u` or `U`
/// * an escape sequence or a single valid character except `'`, `\` or a newline character
///   enclosed in single quotes (`'`)
///
/// Then, a token of type [`Token::Constant`] is returned, without any specifier and a value of
/// type [`ConstantValue::Integer`] holding the numerical value of the contained character.
///
/// ## Inconsistencies with C
///
/// This parser does **not** accept multi-character constants that are defined in the C standard.
/// This behavior might change with future versions.
///
/// # Examples
///
/// ```
/// # use crust::lexer::character_constant;
/// # use crust::token::{Token, Constant, ConstantValue};
/// # use chumsky::Parser;
/// let expected_token = Token::Constant(Constant::new(None, ConstantValue::Integer(b'a' as u64)));
///
/// assert_eq!(character_constant().parse("'a'").into_output(), Some(expected_token));
/// assert_eq!(character_constant().parse("L'a'").into_output(), Some(expected_token));
/// assert_eq!(character_constant().parse("u'a'").into_output(), Some(expected_token));
/// assert_eq!(character_constant().parse("U'a'").into_output(), Some(expected_token));
/// assert!(character_constant().parse("'\n'").has_errors());
/// ```
pub fn character_constant<'src>()
-> impl Parser<'src, &'src str, Token<'src>, extra::Err<Rich<'src, char, Span>>> {
    one_of("LuU")
        .or_not()
        .ignore_then(just('\''))
        .ignore_then(none_of("'\\\n").map(|c| c as u8).or(escape_sequence()))
        .then_ignore(just('\''))
        .map(|c| Token::Constant(Constant::new(None, ConstantValue::Integer(c.into()))))
}

/// Parser for C-style string literals returning the corresponding [`Token::StringLiteral`]
///
/// It matches string literals defined in the following way:
/// * it can begin with an optional prefix - `u8`, `L`, `u` or `U`
/// * an arbitrary number of escape sequences or valid characters except `"`, `\` or a newline
///   character enclosed in double quotes (`"`)
///
/// Then, a token of type [`Token::StringLiteral`] is returned, containing a `&str` of the string's
/// contents
///
/// # Examples
///
/// ```
/// # use crust::lexer::string_literal;
/// # use crust::token::Token;
/// # use chumsky::Parser;
/// assert_eq!(string_literal().parse(r#""a b c""#).into_output(), Some(Token::StringLiteral("a b c")));
/// assert_eq!(string_literal().parse(r#""a\tb\nc""#).into_output(), Some(Token::StringLiteral(r"a\tb\nc")));
/// assert_eq!(string_literal().parse(r#"u8"a b c""#).into_output(), Some(Token::StringLiteral("a b c")));
/// assert!(string_literal().parse("\"\n\"").has_errors());
/// ```
pub fn string_literal<'src>()
-> impl Parser<'src, &'src str, Token<'src>, extra::Err<Rich<'src, char, Span>>> {
    let string_content = none_of("\"\\\n")
        .map(|c| c as u8)
        .or(escape_sequence())
        .repeated()
        .to_slice();

    choice((just("u8").ignored(), one_of("uUL").ignored()))
        .or_not()
        .ignore_then(just('"'))
        .ignore_then(string_content)
        .then_ignore(just('"'))
        .map(Token::StringLiteral)
        .recover_with(skip_then_retry_until(
            any().ignored(),
            one_of("\"\n").ignored(),
        ))
        .labelled("string literal")
}

/// Parser for C-style integer constants returning the corresponding [`Token::Constant`]
///
/// It handles several integer formats:
/// * Hexadecimal constants beginning with `0x`
/// * Octal constants beginning with `0`
/// * Decimal constants
///
/// It also supports standard C integer suffixes like `u`, `l`, `ll` (and their uppercase variants),
/// allowing for unsigned and long/long-long specifications.
///
/// # Errors
///
/// Emits an error if the literal value exceeds the capacity of a `u64`.
///
/// # Examples
///
/// ```
/// # use crust::lexer::integer_constant;
/// # use crust::token::{Token, Constant, ConstantValue};
/// # use chumsky::Parser;
/// # let create_integer_constant = |suffix, n| Token::Constant(Constant::new(suffix, ConstantValue::Integer(n)));
/// assert_eq!(integer_constant().parse("123").into_output(), Some(create_integer_constant(None, 123)));
/// assert_eq!(integer_constant().parse("0xABC").into_output(), Some(create_integer_constant(None, 0xABC)));
/// assert_eq!(integer_constant().parse("0777").into_output(), Some(create_integer_constant(None, 0o777)));
/// assert_eq!(integer_constant().parse("42uL").into_output(), Some(create_integer_constant(Some("uL"), 42)));
/// ```
pub fn integer_constant<'src>()
-> impl Parser<'src, &'src str, Token<'src>, extra::Err<Rich<'src, char, Span>>> {
    let long_long_suffix = choice((just("ll"), just("LL"))).ignored();
    let unsigned_suffix = one_of("uU").ignored();
    let long_suffix = one_of("lL").ignored();

    let integer_suffix = choice((
        unsigned_suffix.then(long_long_suffix).ignored(),
        long_long_suffix.then(unsigned_suffix.or_not()).ignored(),
        unsigned_suffix.then(long_suffix.or_not()).ignored(),
        long_suffix.then(unsigned_suffix.or_not()).ignored(),
    ))
    .to_slice()
    .labelled("integer suffix")
    .or_not();

    choice((
        just("0x")
            .ignore_then(text::digits(16).to_slice())
            .map(|s| (s, 16)),
        just('0')
            .ignore_then(text::digits(8).to_slice())
            .map(|s| (s, 8)),
        text::int(10).map(|s| (s, 10)), // the only place we actually want `text::int`
    ))
    .then(integer_suffix)
    .validate(|((s, radix), suffix): ((_, _), Option<&str>), e, emitter| {
        let val = u64::from_str_radix(s, radix).unwrap_or_else(|_| {
            emitter.emit(Rich::custom(
                e.span(),
                format!("Integer literal '{}' is too large for i64", s),
            ));
            0
        });

        let suffix = if radix != 10
            && ((val > i32::MAX as u64 && val <= u32::MAX as u64) || (val > i64::MAX as u64))
        {
            ConstantSpecifier::from(suffix.unwrap_or_default()).with_unsigned()
        } else {
            suffix.unwrap_or_default().into()
        };
        (val, suffix)
    })
    .map(|(n, suffix)| Token::Constant(Constant::with_specifier(suffix, ConstantValue::Integer(n))))
}

/// Parser for C-style floating-point constants returning the corresponding [`Token::Constant`]
///
/// It supports both decimal and hexadecimal floating-point formats:
/// * Decimal floats: fractional constants (e.g., `12.34`) and exponents (e.g., `1e10`)
/// * Hexadecimal floats: hex fractional constants with binary exponents (e.g., `0x1.ap+3`)
///
/// Floating-point suffixes `f`, `l`, `F`, `L` are supported to determine precision/type.
///
/// # Errors
///
/// Emits an error if the literal cannot be parsed into a 64-bit float.
///
/// # Examples
///
/// ```
/// # use crust::lexer::floating_constant;
/// # use crust::token::{Token, Constant, ConstantValue};
/// # use chumsky::Parser;
/// # let create_floating_constant = |suffix, n| Token::Constant(Constant::new(suffix, ConstantValue::Float(n)));
/// assert_eq!(floating_constant().parse("3.14").into_output(), Some(create_floating_constant(None, 3.14)));
/// assert_eq!(floating_constant().parse("1e-10f").into_output(), Some(create_floating_constant(Some("f"), 1e-10)));
/// assert_eq!(floating_constant().parse("0x1.p1L").into_output(), Some(create_floating_constant(Some("L"), 2.0)));
/// ```
pub fn floating_constant<'src>()
-> impl Parser<'src, &'src str, Token<'src>, extra::Err<Rich<'src, char, Span>>> {
    let fractional_constant = |radix| {
        choice((
            text::digits(radix)
                .or_not()
                .then(just('.'))
                .then(text::digits(radix))
                .ignored(),
            text::digits(radix).then(just('.')).ignored(),
        ))
        .labelled("fractional constant")
    };

    let exponent_part = one_of("eE")
        .then(one_of("+-").or_not())
        .then(text::digits(10))
        .labelled("exponent part");

    let decimal_floating_constant = choice((
        fractional_constant(10)
            .then(exponent_part.or_not())
            .to_slice(),
        text::digits(10).then(exponent_part).to_slice(),
    ))
    .then(one_of("flFL").to_slice().or_not())
    .validate(|(s, suffix), e, emitter| {
        (
            f64::from_str(s).unwrap_or_else(|err| {
                emitter.emit(Rich::custom(
                    e.span(),
                    format!("Failed to parse floating literal '{}': {}", s, err),
                ));
                0f64
            }),
            suffix,
        )
    })
    .map(|(f, suffix)| Token::Constant(Constant::new(suffix, ConstantValue::Float(f))));

    let binary_exponent_part = one_of("pP")
        .then(one_of("+-").or_not())
        .then(text::digits(10))
        .labelled("binary exponent part");

    let hexadecimal_floating_constant = just("0x")
        .then(choice((
            fractional_constant(16).then(binary_exponent_part).ignored(),
            text::digits(16).then(binary_exponent_part).ignored(),
        )))
        .to_slice()
        .then(one_of("flFL").to_slice().or_not())
        .validate(|(s, suffix), e, emitter| {
            (
                hexf_parse::parse_hexf64(s, false).unwrap_or_else(|err| {
                    emitter.emit(Rich::custom(
                        e.span(),
                        format!(
                            "Failed to parse hexadecimal floating literal '{}': {}",
                            s, err
                        ),
                    ));
                    0f64
                }),
                suffix,
            )
        })
        .map(|(f, suffix)| Token::Constant(Constant::new(suffix, ConstantValue::Float(f))));

    choice((decimal_floating_constant, hexadecimal_floating_constant))
}

/// Parser for C punctuators returning the corresponding [`Token::Punctuator`]
///
/// It matches both multi-character punctuators (e.g., `...`, `>>=`, `->`) and
/// single-character punctuators (e.g., `;`, `,`, `+`). Multi-character operators
/// are prioritized to ensure correct greedy matching.
///
/// # Examples
///
/// ```
/// # use crust::lexer::punctuator;
/// # use crust::token::Token;
/// # use chumsky::Parser;
/// assert_eq!(punctuator().parse("...").into_output(), Some(Token::Punctuator(b"...")));
/// assert_eq!(punctuator().parse("+=").into_output(), Some(Token::Punctuator(b"+=")));
/// assert_eq!(punctuator().parse(";").into_output(), Some(Token::Punctuator(b";")));
/// ```
pub fn punctuator<'src>()
-> impl Parser<'src, &'src str, Token<'src>, extra::Err<Rich<'src, char, Span>>> {
    let punctuators = [
        "%:%:", "...", ">>=", "<<=", "%:", "%>", "<%", ":>", "<:", "##", "|=", "^=", "&=", "-=",
        "+=", "%=", "/=", "*=", "||", "&&", "!=", "==", ">=", "<=", ">>", "<<", "--", "++", "->",
    ];
    let multi_char_punctuators = choice(punctuators.map(just));

    choice((
        multi_char_punctuators,
        one_of("%|^?;/:><!~-+*&.,}{)(][=").to_slice(),
    ))
    .to_slice()
    .map(|s: &str| Token::Punctuator(s.as_bytes()))
    .labelled("punctuator")
}

/// Parser for C-style comments, returning no output (ignoring the content)
///
/// It handles:
/// * Single-line comments starting with `//` and extending to the end of the line
/// * Multi-line block comments enclosed in `/*` and `*/`
///
/// Comments are treated as padding/whitespace by the top-level lexer.
///
/// # Examples
///
/// ```
/// # use crust::lexer::comment;
/// # use chumsky::Parser;
/// assert!(comment().parse("// single line").into_output().is_some());
/// assert!(comment().parse("/* multi\nline */").into_output().is_some());
/// ```
pub fn comment<'src>() -> impl Parser<'src, &'src str, (), extra::Err<Rich<'src, char, Span>>> {
    let one_line_comment = just("//").then(none_of('\n').repeated()).ignored();
    let multi_line_comment = just("/*")
        .then(any().and_is(just("*/").not()).repeated())
        .then(just("*/"))
        .ignored();

    choice((one_line_comment, multi_line_comment))
        .labelled("comment")
        .padded()
}

/// Parser for `#line` directives returning a [`Token::LineDirective`]
///
/// It matches linemarkers often found in preprocessed source files. The format expected is:
/// `# <line_num> "<filename>"` followed by optional flags.
///
/// # Errors
///
/// Emits an error if the line number cannot be parsed into a `u32`.
///
/// # Examples
///
/// ```
/// # use crust::lexer::line_directive;
/// # use crust::token::Token;
/// # use chumsky::Parser;
/// let output = line_directive().parse("# 42 \"main.c\"").into_output();
/// assert!(matches!(output, Some(Token::LineDirective { line: 42, filename: "main.c" })));
/// ```
pub fn line_directive<'src>()
-> impl Parser<'src, &'src str, Token<'src>, extra::Err<Rich<'src, char, Span>>> {
    just("#")
        .ignore_then(text::whitespace().at_least(1))
        .ignore_then(text::digits(10).to_slice().validate(|s, e, emitter| {
            u32::from_str(s).unwrap_or_else(|err| {
                emitter.emit(Rich::custom(
                    e.span(),
                    format!("Failed to parse linemarker linenum from '{}': {}", s, err),
                ));
                0
            })
        }))
        .then_ignore(text::whitespace().at_least(1))
        .then_ignore(just('"'))
        .then(none_of('"').repeated().to_slice())
        .then_ignore(just('"'))
        .then_ignore(none_of('\n').repeated())
        .map(|(line, filename)| Token::LineDirective { line, filename })
        .labelled("line directive")
}

/// The top-level parser for the lexical analysis of C-style source code
///
/// This parser combines all sub-parsers (identifiers, constants, punctuators, etc.)
/// and handles source-level spacing and comments. It returns a vector of [`Spanned<Token>`],
/// which includes the token variant and its location in the source code.
///
/// The lexer includes error recovery via `skip_then_retry_until`, allowing it to continue
/// parsing even if a specific token sequence is malformed.
///
/// # Examples
///
/// ```
/// # use crust::lexer::lexer;
/// # use chumsky::Parser;
/// let src = "int main() { return 0; }";
/// let tokens = lexer().parse(src).into_output().unwrap();
/// assert_eq!(tokens.len(), 9); // int, main, (, ), {, return, 0, ;, }
/// ```
pub fn lexer<'src>()
-> impl Parser<'src, &'src str, Vec<Spanned<Token<'src>>>, extra::Err<Rich<'src, char, Span>>> {
    let constant = choice((
        floating_constant(),
        integer_constant(),
        character_constant(),
    ))
    .labelled("constant");

    let token = choice((
        line_directive(),
        identifier(),
        constant,
        punctuator(),
        string_literal(),
    ));

    token
        .map_with(|tok, e| (tok, e.span()))
        .padded_by(comment().repeated())
        .padded()
        .recover_with(skip_then_retry_until(any().ignored(), end()))
        .repeated()
        .collect()
}
