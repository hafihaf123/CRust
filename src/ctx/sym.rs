//! Pre-interned compile-time [`SymId`] constants.
//!
//! Every [`StringInterner`](crate::ctx::StringInterner) seeds slots `0..K`
//! from the same table at construction time, so these constants are valid
//! across all interner instances and can be matched directly in `match` arms.
//!
//! # C-Compatibility Warning
//!
//! Matching a `SymId` checks *spelling*, not *semantic identity*. Always
//! resolve prelude types like [`OPTION`] and [`RESULT`] to their `DefId`
//! during `sema` so user-defined C types with the same name are never confused
//! with `CRust`'s prelude.

use crate::ctx::SymId;

macro_rules! seed_symbols {
    ($($name:ident => $str:literal),* $(,)?) => {
        #[allow(clippy::upper_case_acronyms)]
        #[allow(non_camel_case_types)]
        #[repr(u32)]
        enum Sym {
            $($name),*
        }

        $(
            pub const $name: SymId = SymId(Sym::$name as u32);
        )*

        pub(super) const SEED_TABLE: &[&str] = &[$($str),*];
    };
}

seed_symbols! {
    MAIN => "main",
    SELF => "self",
    SELF_TYPE => "Self",
    IMPORT => "import",

    OPTION => "Option",
    SOME => "Some",
    NONE => "None",
    RESULT => "Result",
    OK => "Ok",
    ERR => "Err",

    FUNC_NAME => "__func__",
    FUNCTION_NAME => "__FUNCTION__",
    PRETTY_FUNCTION => "__PRETTY_FUNCTION__",

    ATTRIBUTE => "__attribute__",
    ATTRIBUTE_UNDER => "__attribute",
    EXTENSION => "__extension__",
    ASM => "asm",
    ASM_UNDER => "__asm",
    ASM_GNU => "__asm__",
    RESTRICT_UNDER => "__restrict",
    RESTRICT_GNU => "__restrict__",
    INLINE_UNDER => "__inline",
    INLINE_GNU => "__inline__",
    CONST_UNDER => "__const",
    CONST_GNU => "__const__",
    VOLATILE_UNDER => "__volatile",
    VOLATILE_GNU => "__volatile__",
    SIGNED_UNDER => "__signed",
    SIGNED_GNU => "__signed__",
    TYPEOF => "typeof",
    TYPEOF_UNDER => "__typeof",
    TYPEOF_GNU => "__typeof__",
    ALIGNOF_UNDER => "__alignof",
    ALIGNOF_GNU => "__alignof__",
    THREAD_GNU => "__thread",
    NONNULL => "_Nonnull",
    NULLABLE => "_Nullable",
    NULL_UNSPECIFIED => "_Null_unspecified",

    BUILTIN_VA_LIST => "__builtin_va_list",
    INT128 => "__int128",
    INT128_T => "__int128_t",
    UINT128_T => "__uint128_t",
    FLOAT16 => "_Float16",
    FLOAT32 => "_Float32",
    FLOAT64 => "_Float64",
    FLOAT128 => "_Float128",
    FLOAT32X => "_Float32x",
    FLOAT64X => "_Float64x",
    FLOAT80_GNU => "__float80",
    FLOAT128_GNU => "__float128",

    DECLSPEC => "__declspec",
    CDECL => "__cdecl",
    STDCALL => "__stdcall",
    FASTCALL => "__fastcall",
    THISCALL => "__thiscall",
    VECTORCALL => "__vectorcall",
    FORCEINLINE => "__forceinline",
    UNALIGNED => "__unaligned",
    PTR32 => "__ptr32",
    PTR64 => "__ptr64",
    INT8_MSVC => "__int8",
    INT16_MSVC => "__int16",
    INT32_MSVC => "__int32",
    INT64_MSVC => "__int64",
}
