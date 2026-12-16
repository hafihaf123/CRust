use crate::ctx::index_vec::define_id;

define_id!(
    /// Unique handle for a View A `.cr` file or virtual buffer in [`SourceMap`](crate::ctx::SourceMap).
    FileId
);

define_id!(
    /// Unique handle for loaded header metadata in [`SourceMap`](crate::ctx::SourceMap).
    HeaderId
);

define_id!(
    /// Unique handle for an interned identifier or synthesized C name in [`StringInterner`](crate::ctx::StringInterner).
    SymId
);

define_id!(TypeId);

define_id!(NodeId);

define_id!(DefId);

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn size_assertions() {
        assert_eq!(size_of::<FileId>(), 4);
        assert_eq!(size_of::<HeaderId>(), 4);
        assert_eq!(size_of::<SymId>(), 4);
        assert_eq!(size_of::<TypeId>(), 4);
        assert_eq!(size_of::<NodeId>(), 4);
        assert_eq!(size_of::<DefId>(), 4);
    }
}
