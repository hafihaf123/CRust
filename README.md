# CRust

<!--toc:start-->

- [CRust](#crust)
  - [Core Goals](#core-goals)
  - [Language Features (Vision)](#language-features-vision)
  - [Current Project Status: Prototype](#current-project-status-prototype)
    - [How it Works](#how-it-works)
  - [Installation and Building](#installation-and-building)
  - [Usage](#usage)
  - [Prototype Roadmap](#prototype-roadmap)
  <!--toc:end-->

**CRust** is a programming language designed to be a bridge between C and Rust.
It aims to provide the expressive syntax and modern features of Rust while
maintaining near-full backward compatibility with C. This allows for the
incremental modernization of existing C codebases without the immediate need
for a full rewrite or complex FFI.

## Core Goals

- **C Compatibility**: Existing C code should compile with CRust.
- **Modern Syntax**: Introduce pattern matching, `impl` blocks, implicit returns
  , and powerful enums.
- **Interoperability**: Seamless use of C libraries.
- **Familiarity**: Maintain C-style syntax where possible to keep it accessible
  for C programmers.

## Language Features (Vision)

- **Variables**: C-style declarations with sized variants (e.g., `int` is
  shorthand for `i32`).
- **Functions & Methods**: Standard C function syntax, plus Rust-style `impl`
  blocks for structs.
- **Types**: Explicitly sized primitives (e.g., `i32`, `u8`, `f64`) mapping to
  C equivalents.
- **Expressions**: Blocks and `if` statements can be used as expressions with
  implicit returns.
- **Pointers & References**: Full C pointer support alongside `&T` as syntactic
  sugar for `*const T` with automatic dereferencing.
- **Memory Management**: Manual allocation (malloc/free) with no ownership or
  borrow checking in this version.
- **Advanced Constructs**: Support for tagged enums, range-based loops, and traits.

## Current Project Status: Prototype

The current implementation is a **prototype** that demonstrates the compilation
pipeline and lexical analysis. It acts as a frontend that leverages the
existing GCC toolchain for code generation.

### How it Works

1. **Preprocessing**: The compiler runs `gcc -E` on the input file to handle
   C-style includes and macros.
2. **Lexing**: Uses the `chumsky` library to tokenize the preprocessed source.
3. **Error Reporting**: High-quality, Rust-style error diagnostics are provided
   via the `ariadne` crate.
4. **Code Generation**: The current prototype reconstructs a C-compatible source
   from the tokens and pipes it into GCC for compilation and linking.

## Installation and Building

Ensure you have the Rust toolchain and GCC installed.

```bash
# Clone the repository
git clone https://github.com/hafihaf123/crust.git
cd crust

# Build the project
cargo build --release

```

## Usage

The CRust compiler supports several command-line arguments for building and debugging:

```bash
crust [FILENAMES]... [OPTIONS] [-- EXTRA_ARGS]...

```

- **`filename`**: One or more source files to compile.
- **`-o, --output <PATH>`**: Specify the output binary name (defaults to `a.out`).
- **`-d, --debug <PATH>`**: Create a debug file containing the captured source
  code sent to GCC.
- **`-- <EXTRA_ARGS>`**: Pass additional arguments directly to the underlying
  GCC command (e.g., `-lpthread`, `-lm`).

## Prototype Roadmap

The next steps for the prototype focus on structural transformations before
potentially moving to a full AST-based compiler:

- **AST Transformation**: Moving from simple token re-emission to a full
  Abstract Syntax Tree to support implicit returns and `impl` blocks.
- **Method Flattening**: Converting `impl` block methods into standard C
  functions.
- **Tagged Enum Transpilation**: Mapping CRust enums to C structs containing
  unions and tags.
- **Syntactic Sugar**: Implementing the `&T` to `*const T` transformation.
