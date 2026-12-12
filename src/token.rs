use chumsky::span::SimpleSpan;
use std::str::FromStr;

pub type Span = SimpleSpan;
pub type Spanned<T> = (T, Span);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Token<'src> {
    Keyword(KeywordType),
    Identifier(&'src str),
    Constant(Constant),
    StringLiteral(&'src str),
    Punctuator(&'src [u8]),
    LineDirective { line: u32, filename: &'src str },
}

impl std::fmt::Display for Token<'_> {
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

#[derive(Clone, Copy, Debug, PartialEq)]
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constant {
    specifier: ConstantSpecifier,
    value: ConstantValue,
}

impl Constant {
    pub fn new(specifier: Option<&str>, value: ConstantValue) -> Self {
        Self::with_specifier(specifier.unwrap_or_default().into(), value)
    }

    pub fn with_specifier(specifier: ConstantSpecifier, value: ConstantValue) -> Self {
        Self { specifier, value }
    }

    pub fn specifier(&self) -> ConstantSpecifier {
        self.specifier
    }

    pub fn value(&self) -> ConstantValue {
        self.value
    }
}

impl std::fmt::Display for Constant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.value, self.specifier)
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ConstantSpecifier {
    size: ConstantSize,
    is_unsigned: bool,
}

impl ConstantSpecifier {
    pub fn with_unsigned(mut self) -> Self {
        self.is_unsigned = true;
        self
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum ConstantSize {
    None,
    Long,
    LongLong,
    Float,
}

impl std::fmt::Display for ConstantSize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConstantSize::None => write!(f, ""),
            ConstantSize::Long => write!(f, "l"),
            ConstantSize::LongLong => write!(f, "ll"),
            ConstantSize::Float => write!(f, "f"),
        }
    }
}

impl From<&str> for ConstantSpecifier {
    fn from(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "u" => Self {
                size: ConstantSize::None,
                is_unsigned: true,
            },
            "l" => Self {
                size: ConstantSize::Long,
                is_unsigned: false,
            },
            "ll" => Self {
                size: ConstantSize::LongLong,
                is_unsigned: false,
            },
            "f" => Self {
                size: ConstantSize::Float,
                is_unsigned: false,
            },
            "ul" | "lu" => Self {
                size: ConstantSize::Long,
                is_unsigned: true,
            },
            "ull" | "llu" => Self {
                size: ConstantSize::LongLong,
                is_unsigned: true,
            },
            _ => Self {
                size: ConstantSize::None,
                is_unsigned: false,
            },
        }
    }
}

impl std::fmt::Display for ConstantSpecifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}{}",
            self.size,
            if self.is_unsigned { "u" } else { "" }
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ConstantValue {
    Integer(u64),
    Float(f64),
}

impl std::fmt::Display for ConstantValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConstantValue::Integer(i) => write!(f, "{i}"),
            ConstantValue::Float(n) => write!(f, "{:.1}", n),
        }
    }
}
