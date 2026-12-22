use std::fmt::Debug;
use std::hash::Hash;
use std::marker::PhantomData;
use std::ops::{Index, IndexMut};
use std::slice::{Iter, IterMut};

/// Conversion contract for typed arena handles used with [`IndexVec`].
///
/// This trait is intentionally sealed (unexported from `ctx`) so downstream
/// modules cannot forge arbitrary IDs via [`Idx::from_usize`].
pub trait Idx: Copy + Eq + Hash + Debug + 'static {
    /// Converts a `usize` index into a typed handle.
    ///
    /// # Panics
    ///
    /// Panics if `idx` exceeds `u32::MAX`.
    fn from_usize(idx: usize) -> Self;

    /// Extracts the `usize` index.
    fn index(self) -> usize;
}

/// Defines a `u32`-backed opaque handle newtype and implements [`Idx`] for it.
///
/// The inner `u32` field is `pub(super)` so only `ctx` (such as [`crate::ctx::sym`])
/// can construct compile-time constant handles.
macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub(super) u32);

        impl $crate::ctx::index_vec::Idx for $name {
            fn from_usize(idx: usize) -> Self {
                Self(u32::try_from(idx).expect("Too big internal identifier index"))
            }

            fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

pub(super) use define_id;

/// A `Vec<T>` indexed exclusively by a strongly typed handle `I`.
///
/// Prevents accidentally indexing one compiler arena with an ID minted by
/// another (e.g., indexing a `TypeId` table with a `DefId`). Intentionally
/// does **not** implement `Deref<Target = [T]>` so raw `usize` indexing cannot
/// bypass type safety.
pub struct IndexVec<I: Idx, T>(Vec<T>, PhantomData<fn(I) -> I>);

impl<I: Idx, T> Default for IndexVec<I, T> {
    fn default() -> Self {
        Self(Vec::default(), PhantomData)
    }
}

impl<I: Idx, T: Clone> Clone for IndexVec<I, T> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), self.1)
    }
}

impl<I: Idx, T: PartialEq> PartialEq for IndexVec<I, T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<I: Idx, T: Eq> Eq for IndexVec<I, T> {}

impl<I: Idx, T: Debug> Debug for IndexVec<I, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl<I: Idx, T> IndexMut<I> for IndexVec<I, T> {
    fn index_mut(&mut self, index: I) -> &mut Self::Output {
        &mut self.0[index.index()]
    }
}

impl<I: Idx, T> Index<I> for IndexVec<I, T> {
    type Output = T;

    fn index(&self, index: I) -> &Self::Output {
        &self.0[index.index()]
    }
}

impl<I: Idx, T> IntoIterator for IndexVec<I, T> {
    type Item = T;

    type IntoIter = <Vec<T> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a, I: Idx, T> IntoIterator for &'a IndexVec<I, T> {
    type Item = &'a T;

    type IntoIter = <&'a Vec<T> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a, I: Idx, T> IntoIterator for &'a mut IndexVec<I, T> {
    type Item = &'a mut T;

    type IntoIter = <&'a mut Vec<T> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut()
    }
}

impl<I: Idx, T> IndexVec<I, T> {
    #[must_use]
    pub fn new() -> Self {
        Self(Vec::new(), PhantomData)
    }

    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self(Vec::with_capacity(capacity), PhantomData)
    }

    #[must_use]
    pub fn next_index(&self) -> I {
        I::from_usize(self.0.len())
    }

    pub fn push(&mut self, value: T) -> I {
        let idx = self.next_index();
        self.0.push(value);
        idx
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, idx: I) -> Option<&T> {
        self.0.get(idx.index())
    }

    pub fn get_mut(&mut self, idx: I) -> Option<&mut T> {
        self.0.get_mut(idx.index())
    }

    pub fn iter(&self) -> Iter<'_, T> {
        self.0.iter()
    }

    pub fn iter_mut(&mut self) -> IterMut<'_, T> {
        self.0.iter_mut()
    }

    pub fn iter_enumerated(&self) -> impl ExactSizeIterator<Item = (I, &T)> {
        self.0
            .iter()
            .enumerate()
            .map(|(i, v)| (I::from_usize(i), v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    define_id!(TestId);

    macro_rules! ivec {
        ($($x:expr),+ $(,)?) => {
            {
                let mut ivec = IndexVec::new();
                $(
                    ivec.push($x);
                )*
                ivec
            }
        };
    }

    #[test]
    fn sequential_minting() {
        let mut v = IndexVec::new();

        assert_eq!(v.len(), 0);
        assert!(v.is_empty());

        let next_i: TestId = v.next_index();
        let i = v.push(0);

        assert_eq!(i, next_i);
        assert_eq!(v.len(), 1);
        assert!(!v.is_empty());
    }

    #[test]
    fn access_and_bounds() {
        let mut v = IndexVec::new();

        let i: TestId = v.push(0);

        assert_eq!(v[i], 0);
        assert_eq!(v.get(i), Some(&0));

        v[i] = 1;

        assert_eq!(v[i], 1);
        assert_eq!(v.get(i), Some(&1));

        let val_mut = v.get_mut(i).unwrap();
        assert_eq!(*val_mut, 1);

        *val_mut = 42;
        assert_eq!(v[i], 42);
        assert_eq!(v.get(i), Some(&42));

        let next_i = v.next_index();
        assert_eq!(v.get(next_i), None);
        assert_eq!(v.get_mut(next_i), None);
    }

    #[test]
    fn correct_default_impl() {
        struct NotDefault;

        let v: IndexVec<TestId, NotDefault> = IndexVec::default();

        assert_eq!(v.len(), 0);
        assert!(v.is_empty());
    }

    #[test]
    fn iteration_fidelity() {
        let mut ivec: IndexVec<TestId, _> = ivec![0, 1, 2, 3];

        let mut iter = ivec.iter();
        assert_eq!(iter.next(), Some(&0));
        assert_eq!(iter.next(), Some(&1));
        assert_eq!(iter.next(), Some(&2));
        assert_eq!(iter.next(), Some(&3));
        assert_eq!(iter.next(), None);

        let mut iter_mut = ivec.iter_mut();
        assert_eq!(iter_mut.next(), Some(&mut 0));
        assert_eq!(iter_mut.next(), Some(&mut 1));
        assert_eq!(iter_mut.next(), Some(&mut 2));
        assert_eq!(iter_mut.next(), Some(&mut 3));
        assert_eq!(iter_mut.next(), None);

        let mut iter_enum = ivec.iter_enumerated();
        assert_eq!(iter_enum.len(), 4);
        assert_eq!(iter_enum.next(), Some((TestId(0), &0)));
        assert_eq!(iter_enum.next(), Some((TestId(1), &1)));
        assert_eq!(iter_enum.next(), Some((TestId(2), &2)));
        assert_eq!(iter_enum.next(), Some((TestId(3), &3)));
        assert_eq!(iter_enum.next(), None);
    }

    #[test]
    fn trait_behaviour() {
        let vec = vec![1, 2, 3];
        let ivec: IndexVec<TestId, _> = IndexVec(vec.clone(), PhantomData);

        assert_eq!(format!("{ivec:?}"), format!("{:?}", vec));
    }
}
