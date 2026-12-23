macro_rules! diag_code {
    ($(#[$diag_meta:meta])* $diag_name:ident => {
        $($(#[$sub_meta:meta])* $sub_name:ident ($sub_variant:ident): $sub_str:literal => {
            $($(#[$code_meta:meta])* $code_id:ident => $code_str:literal),* $(,)?
        });* $(;)?
    }) => {
        $(
            $(#[$sub_meta])*
            #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
            pub enum $sub_name {
                $(
                    $(#[$code_meta])*
                    $code_id
                ),*
            }

            impl $sub_name {
                pub const fn as_str(self) -> &'static str {
                    match self {
                        $(Self::$code_id => concat!($sub_str, $code_str)),*
                    }
                }
            }

            impl From<$sub_name> for $diag_name {
                fn from(value: $sub_name) -> Self {
                    Self::$sub_variant(value)
                }
            }

            impl std::fmt::Display for $sub_name {
                fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str(self.as_str())
                }
            }
        )*

        $(#[$diag_meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
        pub enum $diag_name {
            $(
                $(#[$sub_meta])*
                $sub_variant($sub_name)
            ),*
        }

        impl $diag_name {
            pub const ALL: &[Self] = &[$($(Self::$sub_variant($sub_name::$code_id)),*),*];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$sub_variant(variant) => variant.as_str()),*
                }
            }
        }

        impl std::fmt::Display for $diag_name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

diag_code!(
    /// Enumeration of all possible compiler diagnostic errors and warnings,
    /// grouped by pipeline stage
    DiagCode => {
        /// Compiler diagnostic codes for the preprocessing and module importing stage
        PreprocCode (Preproc): "CR01" => {
            MalformedImport => "01",
            UnclosedCrustPragma => "02",
        };
        /// Compiler diagnostic codes for the lexer stage
        LexerCode (Lex): "CR02" => {
            UnterminatedLiteral => "01",
            InvalidEscape => "02",
        };
        /// Compiler diagnostic codes for the parser stage
        ParserCode (Parse): "CR03" => {
            UnexpectedToken => "01",
        };
        /// Compiler diagnostic codes for the semantic analysis stage
        SemanticCode (Sema): "CR04" => {
            TypeMismatch => "01",
            NonExhaustiveSwitch => "02",
        };
        /// Compiler diagnostic codes for the patching and multi-config emission stage
        PatchCode (Patch): "CR05" => {
            CrustSyntaxInDefine => "01",
        };
    }
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_consistency() {
        macro_rules! assert_prefix {
            ($val:ident, $code:ident, $prefix:expr) => {{
                let s = $val.as_str();
                assert_eq!(s.len(), 6);
                assert!(s.starts_with($prefix));
                assert!(s[4..6].bytes().all(|b| b.is_ascii_digit()) && &s[4..6] != "00");

                assert_eq!(DiagCode::from(*$code), *$val);
                assert_eq!($code.as_str(), s);
                assert_eq!(format!("{}", $code), s);
                assert_eq!(format!("{}", $val), s);
            }};
        }

        for val in DiagCode::ALL {
            match val {
                DiagCode::Preproc(code) => assert_prefix!(val, code, "CR01"),
                DiagCode::Lex(code) => assert_prefix!(val, code, "CR02"),
                DiagCode::Parse(code) => assert_prefix!(val, code, "CR03"),
                DiagCode::Sema(code) => assert_prefix!(val, code, "CR04"),
                DiagCode::Patch(code) => assert_prefix!(val, code, "CR05"),
            }
        }
    }

    #[test]
    fn name_collisions() {
        for (i, code_1) in DiagCode::ALL.iter().enumerate() {
            for code_2 in DiagCode::ALL.iter().skip(i + 1) {
                assert_ne!(code_1.as_str(), code_2.as_str());
            }
        }
    }

    #[test]
    fn size_assertion() {
        assert!(size_of::<DiagCode>() <= 2);
    }
}
