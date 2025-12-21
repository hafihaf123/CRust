use std::fs;

use ariadne::{Color, Label, Report, ReportKind, sources};
use chumsky::error::Rich;

use crate::token::{Spanned, Token};

pub fn display_errors(
    filename: &str,
    src: &str,
    errors: Vec<Rich<'_, char>>,
    tokens: Option<&Vec<Spanned<Token>>>,
) {
    for e in errors {
        let span = e.span();

        // 1. Find the last GCC directive before the error to determine file/line provenance
        let mut original_file = filename;
        let mut original_line = 1;
        let mut last_directive_offset = 0;

        if let Some(toks) = tokens {
            for (tok, tok_span) in toks {
                if tok_span.start > span.start {
                    break;
                }
                if let Token::LineDirective { line, filename } = tok {
                    original_file = filename;
                    original_line = *line;
                    last_directive_offset = tok_span.end;
                }
            }
        }

        // 2. Calculate coordinates in the preprocessed source
        let pre_error_chars: Vec<char> = src.chars().take(span.start).collect();

        // Calculate column as the number of characters since the last newline
        let column = pre_error_chars
            .iter()
            .rev()
            .position(|&c| c == '\n')
            .unwrap_or(pre_error_chars.len());

        // Count newlines between the marker and the error
        let lines_since = src
            .chars()
            .skip(last_directive_offset)
            .take(span.start - last_directive_offset)
            .filter(|&c| c == '\n')
            .count();

        let final_line = if lines_since > 0 {
            original_line + (lines_since as u32) - 1
        } else {
            original_line
        };

        // 3. Map the offset to the original source file so Ariadne can show the snippet
        let original_src = fs::read_to_string(original_file).unwrap_or_default();
        let mut mapped_offset = 0;
        let mut current_line = 1;

        // Find the byte offset of the start of 'final_line' in the original file
        for line_text in original_src.split_inclusive('\n') {
            if current_line == final_line {
                mapped_offset += column;
                break;
            }
            mapped_offset += line_text.chars().count();
            current_line += 1;
        }

        let mapped_range = mapped_offset..(mapped_offset + (span.end - span.start));

        // 4. Fix the "found" message by pulling the char from the original source
        let found_char = original_src.chars().nth(mapped_offset);
        let mapped_e = e.map_token(|_| {
            found_char
                .map(|c| c.to_string())
                .unwrap_or_else(|| "end of file".to_string())
        });

        // 4. Build the Report using the MAPPED span and the ORIGINAL source
        Report::build(
            ReportKind::Error,
            (original_file.to_string(), mapped_range.clone()),
        )
        .with_message(mapped_e.to_string())
        .with_label(
            Label::new((original_file.to_string(), mapped_range))
                .with_message(mapped_e.reason().to_string())
                .with_color(Color::Red),
        )
        .finish()
        .print(sources([(original_file.to_string(), original_src)]))
        .unwrap();
    }
}
