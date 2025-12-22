use chumsky::{
    IterParser, Parser,
    error::Rich,
    extra,
    prelude::{any, choice, end, just, none_of, one_of, skip_then_retry_until},
    text,
};
use std::str::FromStr;

use crate::token::*;

fn identifier<'src>()
-> impl Parser<'src, &'src str, Token<'src>, extra::Err<Rich<'src, char, Span>>> {
    text::ascii::ident()
        .map(|ident: &str| match ident.parse::<KeywordType>() {
            Ok(keyword) => Token::Keyword(keyword),
            _ => Token::Identifier(ident),
        })
        .labelled("identifier")
}

fn escape_sequence<'src>() -> impl Parser<'src, &'src str, u8, extra::Err<Rich<'src, char, Span>>> {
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
                    format!("Invalid dexadecimal escape sequence '{}': {}", s, err),
                ));
                0
            })
        })
        .labelled("hexadecimal escape sequence");

    let octal_escape_sequence = one_of('0'..'7')
        .repeated()
        .at_least(1)
        .at_most(3)
        .collect::<String>()
        .validate(|s, e, emitter| {
            u8::from_str_radix(&s, 8).unwrap_or_else(|err| {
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

fn character_constant<'src>()
-> impl Parser<'src, &'src str, Token<'src>, extra::Err<Rich<'src, char, Span>>> {
    one_of("LuU")
        .or_not()
        .ignore_then(just('\''))
        .ignore_then(none_of("'\\\n").map(|c| c as u8).or(escape_sequence()))
        .then_ignore(just('\''))
        .map(|c| Token::Constant(Constant::new(None, ConstantValue::Integer(c.into()))))
}

fn string_literal<'src>()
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
            any().ignored(),          // Skip everything except quote or newline
            one_of("\"\n").ignored(), // Try to find the closing quote
        ))
        .labelled("string literal")
}

fn integer_constant<'src>()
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

fn floating_constant<'src>()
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

fn punctuator<'src>()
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

fn comment<'src>() -> impl Parser<'src, &'src str, (), extra::Err<Rich<'src, char, Span>>> {
    let one_line_comment = just("//").then(none_of('\n').repeated()).ignored();
    let multi_line_comment = just("/*")
        .then(any().and_is(just("*/").not()).repeated())
        .then(just("*/"))
        .ignored();

    choice((one_line_comment, multi_line_comment))
        .labelled("comment")
        .padded()
}

fn line_directive<'src>()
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
