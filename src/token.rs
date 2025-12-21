use chumsky::span::SimpleSpan;
use std::str::FromStr;

pub type Span = SimpleSpan;
pub type Spanned<T> = (T, Span);

#[derive(Clone, Debug, PartialEq)]
pub enum Token<'src> {
    Keyword(KeywordType),
    Identifier(&'src str),
    Constant(ConstantType),
    StringLiteral(&'src str),
    Punctuator(&'src [u8]),
    LineDirective { line: u32, filename: &'src str },
}

impl<'src> std::fmt::Display for Token<'src> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Token::Keyword(keyword_type) => write!(f, "{keyword_type} "),
            Token::Identifier(s) => write!(f, "{s} "),
            Token::Constant(constant_type) => write!(f, "{constant_type} "),
            Token::StringLiteral(s) => write!(f, "\"{s}\" "),
            Token::Punctuator(p) => {
                write!(f, "{} ", str::from_utf8(p).map_err(|_| std::fmt::Error)?)
            }
            Token::LineDirective { line, filename } => write!(f, "\n# {line} \"{filename}\"\n"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum KeywordType {
    Auto,
    Break,
    Case,
    Char,
    Const,
    Continue,
    Default,
    Do,
    Double,
    Else,
    Enum,
    Extern,
    Float,
    For,
    Goto,
    If,
    Inline,
    Int,
    Long,
    Register,
    Restrict,
    Return,
    Short,
    Signed,
    Sizeof,
    Static,
    Struct,
    Switch,
    Typedef,
    Union,
    Unsigned,
    Void,
    Volatile,
    While,
    Alignas,
    Alignof,
    Atomic,
    Bool,
    Complex,
    Generic,
    Imaginary,
    Noreturn,
    StaticAssert,
    ThreadLocal,
}

impl std::fmt::Display for KeywordType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeywordType::Auto => write!(f, "auto"),
            KeywordType::Break => write!(f, "break"),
            KeywordType::Case => write!(f, "case"),
            KeywordType::Char => write!(f, "char"),
            KeywordType::Const => write!(f, "const"),
            KeywordType::Continue => write!(f, "continue"),
            KeywordType::Default => write!(f, "default"),
            KeywordType::Do => write!(f, "do"),
            KeywordType::Double => write!(f, "double"),
            KeywordType::Else => write!(f, "else"),
            KeywordType::Enum => write!(f, "enum"),
            KeywordType::Extern => write!(f, "extern"),
            KeywordType::Float => write!(f, "float"),
            KeywordType::For => write!(f, "for"),
            KeywordType::Goto => write!(f, "goto"),
            KeywordType::If => write!(f, "if"),
            KeywordType::Inline => write!(f, "inline"),
            KeywordType::Int => write!(f, "int"),
            KeywordType::Long => write!(f, "long"),
            KeywordType::Register => write!(f, "register"),
            KeywordType::Restrict => write!(f, "restrict"),
            KeywordType::Return => write!(f, "return"),
            KeywordType::Short => write!(f, "short"),
            KeywordType::Signed => write!(f, "signed"),
            KeywordType::Sizeof => write!(f, "sizeof"),
            KeywordType::Static => write!(f, "static"),
            KeywordType::Struct => write!(f, "struct"),
            KeywordType::Switch => write!(f, "switch"),
            KeywordType::Typedef => write!(f, "typedef"),
            KeywordType::Union => write!(f, "union"),
            KeywordType::Unsigned => write!(f, "unsigned"),
            KeywordType::Void => write!(f, "void"),
            KeywordType::Volatile => write!(f, "volatile"),
            KeywordType::While => write!(f, "while"),
            KeywordType::Alignas => write!(f, "_Alignas"),
            KeywordType::Alignof => write!(f, "_Alignof"),
            KeywordType::Atomic => write!(f, "_Atomic"),
            KeywordType::Bool => write!(f, "_Bool"),
            KeywordType::Complex => write!(f, "_Complex"),
            KeywordType::Generic => write!(f, "_Generic"),
            KeywordType::Imaginary => write!(f, "_Imaginary"),
            KeywordType::Noreturn => write!(f, "_Noreturn"),
            KeywordType::StaticAssert => write!(f, "_Static_assert"),
            KeywordType::ThreadLocal => write!(f, "_Thread_local"),
        }
    }
}

impl FromStr for KeywordType {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "auto" => Self::Auto,
            "break" => Self::Break,
            "case" => Self::Case,
            "char" => Self::Char,
            "const" => Self::Const,
            "continue" => Self::Continue,
            "default" => Self::Default,
            "do" => Self::Do,
            "double" => Self::Double,
            "else" => Self::Else,
            "enum" => Self::Enum,
            "extern" => Self::Extern,
            "float" => Self::Float,
            "for" => Self::For,
            "goto" => Self::Goto,
            "if" => Self::If,
            "inline" => Self::Inline,
            "int" => Self::Int,
            "long" => Self::Long,
            "register" => Self::Register,
            "restrict" => Self::Restrict,
            "return" => Self::Return,
            "short" => Self::Short,
            "signed" => Self::Signed,
            "sizeof" => Self::Sizeof,
            "static" => Self::Static,
            "struct" => Self::Struct,
            "switch" => Self::Switch,
            "typedef" => Self::Typedef,
            "union" => Self::Union,
            "unsigned" => Self::Unsigned,
            "void" => Self::Void,
            "volatile" => Self::Volatile,
            "while" => Self::While,
            "_Alignas" => Self::Alignas,
            "_Alignof" => Self::Alignof,
            "_Atomic" => Self::Atomic,
            "_Bool" => Self::Bool,
            "_Complex" => Self::Complex,
            "_Generic" => Self::Generic,
            "_Imaginary" => Self::Imaginary,
            "_Noreturn" => Self::Noreturn,
            "_Static_Assert" => Self::StaticAssert,
            "_Thread_Local" => Self::ThreadLocal,
            _ => return Err(()),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConstantType {
    Integer(u64),
    Float(f64),
    Character(u8),
}

impl std::fmt::Display for ConstantType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConstantType::Integer(i) => write!(f, "{i}"),
            ConstantType::Float(n) => write!(f, "{n}"),
            ConstantType::Character(c) => write!(f, "{c}"),
        }
    }
}
