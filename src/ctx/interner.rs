use std::rc::Rc;

use rustc_hash::{FxBuildHasher, FxHashMap};

use crate::ctx::{IndexVec, SymId, sym::SEED_TABLE};

/// Map of loaded symbols and their textual representation.
///
/// Every distinct loaded symbol gets its unique [`SymId`] handle. Interning the same
/// string skips allocation and returns the [`SymId`] of the stored symbol.
///
/// Every interner is first seeded by values from the [`sym`](crate::ctx::sym) module.
#[derive(Debug)]
pub struct StringInterner {
    strings: IndexVec<SymId, Rc<str>>,
    map: FxHashMap<Rc<str>, SymId>,
}

impl StringInterner {
    /// Constructs a new [`StringInterner`], seeded by values from the [`sym`](crate::ctx::sym)
    /// module
    #[must_use]
    pub fn new() -> Self {
        let capacity = SEED_TABLE.len();
        let strings = IndexVec::with_capacity(capacity);
        let map = FxHashMap::with_capacity_and_hasher(capacity, FxBuildHasher);

        let mut interner = Self { strings, map };
        for seed in SEED_TABLE {
            interner.insert_new(seed);
        }

        interner
    }

    fn insert_new(&mut self, text: &str) -> SymId {
        debug_assert!(!self.map.contains_key(text));

        let text_rc: Rc<str> = Rc::from(text);
        let id = self.strings.push(text_rc.clone());
        self.map.insert(text_rc, id);
        id
    }

    /// Performs a lookup for a symbol with the specified textual representation, returning
    /// its [`SymId`].
    ///
    /// If the symbol is not interned, returns [`Option::None`].
    #[must_use]
    pub fn lookup(&self, text: &str) -> Option<SymId> {
        self.map.get(text).copied()
    }

    /// Interns `text` and returns its canonical [`SymId`].
    ///
    /// Performs zero heap allocations when `text` is already present.
    pub fn intern(&mut self, text: &str) -> SymId {
        if let Some(id) = self.lookup(text) {
            return id;
        }
        self.insert_new(text)
    }

    /// Returns the textual representation of a symbol based on its [`SymId`].
    ///
    /// # Panics
    ///
    /// Panics if the provided `id` is out of bounds for the `strings` vector of interned symbols.
    #[must_use]
    pub fn resolve(&self, id: SymId) -> &str {
        &self.strings[id]
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.strings.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }
}

impl Default for StringInterner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use crate::ctx::sym;

    use super::*;

    #[test]
    #[allow(clippy::cast_possible_truncation)]
    fn seed_synchronization() {
        let interner = StringInterner::new();

        assert_eq!(interner.len(), SEED_TABLE.len());

        for (i, &seed) in SEED_TABLE.iter().enumerate() {
            assert_eq!(interner.resolve(SymId(i as u32)), seed);
            assert_eq!(interner.lookup(seed), Some(SymId(i as u32)));
        }

        assert_eq!(interner.resolve(sym::MAIN), "main");
        assert_eq!(interner.resolve(sym::OPTION), "Option");
    }

    #[test]
    fn deduplication() {
        let mut interner = StringInterner::new();

        let len = interner.len();

        assert_eq!(interner.intern(SEED_TABLE[sym::MAIN.0 as usize]), sym::MAIN);
        assert_eq!(interner.len(), len);

        let new_sym = "new symbol";
        let new_id = interner.intern(new_sym);
        assert_eq!(interner.intern(new_sym), new_id);
        assert_eq!(interner.len(), len + 1);
    }

    #[test]
    fn distinctness() {
        let mut interner = StringInterner::new();

        macro_rules! assert_all_ne {
            ($($arg:expr),* $(,)?) => {
                let vals = [ $( &$arg ),* ];

                for i in 0..vals.len() {
                    for j in (i + 1)..vals.len() {
                        assert_ne!(vals[i], vals[j]);
                    }
                }
            };
        }

        macro_rules! intern_and_check_distinct {
            ($($ident:ident => $str:expr);* $(;)?) => {
                $(
                    let $ident = interner.intern($str);
                )*
                assert_all_ne!($($ident),*);
                $(
                    assert_eq!(interner.resolve($ident), $str);
                )*
            };
        }

        intern_and_check_distinct! {
            blank => "";
            a => "a";
            ab => "ab";
            utf8 => "ůľščťžýáíéäúňô\u{1F980}"
        }
    }

    #[test]
    fn lookup_readonly() {
        let interner = StringInterner::new();

        let len = interner.len();

        assert_eq!(interner.lookup("unseen symbol"), None);
        assert_eq!(interner.len(), len);
    }

    #[test]
    fn cross_instance_consistency() {
        let interner_1 = StringInterner::new();
        let interner_2 = StringInterner::new();

        for ((str1, id1), (str2, id2)) in interner_1.map.iter().zip(interner_2.map) {
            assert_eq!(str1, &str2);
            assert_eq!(id1, &id2);
        }
    }
}
