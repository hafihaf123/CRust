mod args;
mod error;
mod lexer;
pub mod token;

use args::Cli;
use chumsky::Parser;
use clap::Parser as CliParser;
use error::display_errors;
use lexer::lexer;
use std::{
    fs::{File, OpenOptions},
    io::Write,
    process::{Command, Stdio},
};
use tempfile::NamedTempFile;

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    let mut object_files = Vec::new();

    for input_file in cli.filename {
        let preprocessed = String::from_utf8(
            Command::new("gcc")
                .arg("-E")
                .arg(&input_file)
                .output()
                .expect("failed to run gcc preprocessor")
                .stdout,
        )
        .unwrap();

        let duplicated_directives = ["#ident", "#pragma", "#define", "#undef"];
        let preprocessed = preprocessed
            .lines()
            .filter(|line| {
                !duplicated_directives
                    .iter()
                    .any(|directive| line.starts_with(directive))
            })
            .collect::<Vec<_>>()
            .join("\n");

        let (tokens, errors) = lexer().parse(&preprocessed).into_output_errors();

        if !errors.is_empty() {
            display_errors(&input_file, &preprocessed, errors, tokens.as_ref());
            return Err(format!("Failed to parse file '{}'", &input_file));
        } else if let Some(toks) = tokens {
            let output = toks.iter().fold(String::new(), |mut buf, (token, _)| {
                buf.push_str(&token.to_string());
                buf
            });

            let (stdout_cfg, stderr_cfg) = if let Some(ref path) = cli.debug {
                let file = File::create(path).expect("Failed to create debug file");
                let stderr_file = file.try_clone().expect("Failed to clone file handle");

                (Stdio::from(file), Stdio::from(stderr_file))
            } else {
                (Stdio::null(), Stdio::null())
            };

            let temp_object_file = NamedTempFile::new().expect("Failed to create a temporary file");

            let mut child = Command::new("gcc")
                .args([
                    "-x",
                    "c",
                    "-c",
                    "-o",
                    temp_object_file.path().to_str().unwrap(),
                    "-",
                ])
                .args(&cli.extra_args)
                .stdin(Stdio::piped())
                .stdout(stdout_cfg)
                .stderr(stderr_cfg)
                .spawn()
                .expect("failed to start gcc");

            object_files.push(temp_object_file);

            {
                let mut stdin = child.stdin.take().expect("Failed to open stdin");
                stdin
                    .write_all(output.as_bytes())
                    .expect("Failed to write to stdin");
                // stdin is dropped here, closing the pipe
            }

            let status = child.wait().expect("Failed to wait on gcc");

            if let Some(ref path) = cli.debug {
                let mut file = OpenOptions::new()
                    .append(true)
                    .open(path)
                    .expect("Failed to open debug file for appending");

                writeln!(file, "\n--- Captured Source Code ---").unwrap();
                file.write_all(output.as_bytes())
                    .expect("Failed to append output to debug file");
            }

            if status.success() {
                println!("Compilation of '{}' successful!", input_file);
            } else {
                return Err(format!(
                    "Compilation of '{}' failed with status: {}",
                    input_file, status
                ));
            }
        } else {
            return Err(format!("No errors nor tokens for {}", input_file));
        }
    }

    let link_status = Command::new("gcc")
        .args(object_files.iter().map(|f| f.path().to_str().unwrap()))
        .arg("-o")
        .arg(cli.output.unwrap_or_else(|| "a.out".to_string()))
        .args(&cli.extra_args) // Include -lpthread, -lm, etc.
        .status()
        .expect("Failed to run linker");

    if link_status.success() {
        println!("Linking successful!");
        Ok(())
    } else {
        Err(format!("Linking failed with status: {}", link_status))
    }
}
