#![doc = include_str!("../README.md")]

pub mod args;
pub mod error;
pub mod lexer;
pub use lexer::lexer;
pub mod token;
