use std::env;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::slice::Iter;
use std::{fs, io, rc::Rc};

use rustc_hash::FxHashMap;

use crate::ctx::span::{ByteSpan, LineCol, SourceOrigin};
use crate::ctx::{FileId, HeaderId, IndexVec};

/// View A loaded `CRust` source buffer owned by [`SourceMap`].
///
/// Contains the `display_path`, which is a path relative to the specified
/// `cwd` of the [`SourceMap`], the `canonical_path`, which is an absolute
/// canonicalized path to the file, the loaded source code string in `src`
/// and a `line_starts` vector, which contains the byte offsets of line
/// starts. For empty source, the `line_starts` vector is empty, otherwise
/// it starts with a 0 for the first line and the length of the `line_starts`
/// vector is the count of source code lines.
pub struct SourceFile {
    display_path: Rc<Path>,
    canonical_path: Option<Rc<Path>>,
    src: String,
    line_starts: Vec<usize>,
}

/// Metadata of a loaded header owned by `HeaderTable` in [`SourceMap`].
///
/// Contains the `path` identifying the header and two flags:
/// - **`is_system`:** it is marked as a system header by a preprocessor
///   directive
/// - **`is_synthetic`:** the loaded path contains the synthetic `<...>`
///   markers
pub struct HeaderInfo {
    path: Rc<Path>,
    is_system: bool,
    is_synthetic: bool,
}

#[derive(Default)]
struct HeaderTable {
    headers: IndexVec<HeaderId, HeaderInfo>,
    path_to_id: FxHashMap<Rc<Path>, HeaderId>,
}

/// Map of the View A source buffers and loaded headers.
///
/// Contains both a [`Path`] -> [`FileId`] cache and a [`FileId`] -> [`SourceFile`]
/// mapping. Every loaded source file gets its own [`FileId`] and both its display and
/// canonical paths get stored in the path cache. See [`SourceMap::load_file`] for more
/// detailed information about source file loading and caching.
///
/// Also contains a `header_table` for loading and caching headers using the [`HeaderId`]
/// handle. It is similar to the source file loading, with one difference - headers'
/// contents are not eagerly loaded, saving only the header metadata in the [`HeaderInfo`]
/// structure.
///
/// Has an optional `cwd` field, which is used to resolve relative display paths of the
/// loaded source files. If this field is not provided, the display paths of the loaded
/// [`SourceFile`]s are the same as their canonical paths.
pub struct SourceMap {
    files: IndexVec<FileId, SourceFile>,
    path_cache: FxHashMap<Rc<Path>, FileId>,
    header_table: HeaderTable,
    cwd: Option<PathBuf>,
}

impl SourceFile {
    fn new(display_path: Rc<Path>, canonical_path: Option<Rc<Path>>, src: String) -> Self {
        Self {
            display_path,
            canonical_path,
            line_starts: Self::line_starts(&src),
            src,
        }
    }

    fn line_starts(src: &str) -> Vec<usize> {
        if src.is_empty() {
            return Vec::new();
        }

        let bytes = src.as_bytes();
        let bytes_len = bytes.len();
        std::iter::once(0)
            .chain(bytes.iter().enumerate().filter_map(|(i, &byte)| {
                if byte == b'\n' && i + 1 < bytes_len {
                    Some(i + 1)
                } else {
                    None
                }
            }))
            .collect()
    }

    fn line_range_raw(&self, line: usize) -> Option<Range<usize>> {
        let line_checked = line.checked_sub(1)?;
        let &start = self.line_starts.get(line_checked)?;
        let end = self
            .line_starts
            .get(line)
            .copied()
            .unwrap_or(self.src.len());
        Some(start..end)
    }

    fn line_range_content(&self, line: usize) -> Option<Range<usize>> {
        let raw = self.line_range_raw(line)?;
        let start = raw.start;
        let line_bytes = &self.src.as_bytes()[raw];

        let trimmed = line_bytes
            .strip_suffix(b"\r\n")
            .or_else(|| line_bytes.strip_suffix(b"\n"))
            .unwrap_or(line_bytes);

        Some(start..(start + trimmed.len()))
    }

    /// Computes the line and column metadata from a byte offset in the file.
    ///
    /// Returns the [`LineCol`] structure with 1-based line and column offsets.
    /// Empty source buffer returns line 1, col 1. The byte offset is clamped to
    /// the source buffer length.
    ///
    /// The column offset is computed by counting **UTF-8 scalar values**, not
    /// raw bytes.
    ///
    /// The line number is found with `O(log N)` time complexity, where N is the
    /// total number of lines of the source buffer.
    ///
    /// # Panics
    ///
    /// Panics when `byte_offset` does not fall on a valid UTF-8 character boundary.
    #[allow(clippy::cast_possible_truncation)]
    #[must_use]
    pub fn line_col(&self, byte_offset: u32) -> LineCol {
        if self.src.is_empty() {
            return LineCol { line: 1, col: 1 };
        }

        let byte_offset = (byte_offset as usize).min(self.src.len());

        let line = self.line_starts.partition_point(|&n| n <= byte_offset);
        let col = self.src[self.line_starts[line - 1]..byte_offset]
            .chars()
            .count()
            + 1;

        LineCol {
            line: line as u32,
            col: col as u32,
        }
    }

    #[must_use]
    pub fn display_path(&self) -> &Path {
        &self.display_path
    }

    #[must_use]
    pub fn canonical_path(&self) -> Option<&Path> {
        self.canonical_path.as_deref()
    }

    #[must_use]
    pub fn src(&self) -> &str {
        &self.src
    }

    #[allow(clippy::cast_possible_truncation)]
    #[must_use]
    pub fn line_count(&self) -> u32 {
        self.line_starts.len() as u32
    }
}

impl HeaderInfo {
    fn new(path_rc: Rc<Path>, is_system: bool, is_synthetic: bool) -> Self {
        Self {
            path: path_rc,
            is_system,
            is_synthetic,
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn is_system(&self) -> bool {
        self.is_system
    }

    #[must_use]
    pub fn is_synthetic(&self) -> bool {
        self.is_synthetic
    }
}

impl HeaderTable {
    fn lookup(&self, path: &Path) -> Option<HeaderId> {
        self.path_to_id.get(path).copied()
    }

    fn load(&mut self, path: &Path, is_system: bool, is_synthetic: bool) -> HeaderId {
        if let Some(id) = self.lookup(path) {
            let header_entry = self
                .headers
                .get_mut(id)
                .expect("ICE: header table is de-synchronized");
            header_entry.is_system |= is_system;
            header_entry.is_synthetic |= is_synthetic;
            return id;
        }
        let path_rc: Rc<Path> = Rc::from(path);
        let id = self
            .headers
            .push(HeaderInfo::new(path_rc.clone(), is_system, is_synthetic));
        self.path_to_id.insert(path_rc, id);
        id
    }
}

impl Default for SourceMap {
    fn default() -> Self {
        let cwd = env::current_dir().and_then(fs::canonicalize).ok();
        Self::from_cwd(cwd)
    }
}

impl SourceMap {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Constructs a new [`SourceMap`] with the specified working directory
    pub fn with_cwd(cwd: impl AsRef<Path>) -> Self {
        Self::from_cwd(Some(
            fs::canonicalize(&cwd).unwrap_or_else(|_| cwd.as_ref().to_path_buf()),
        ))
    }

    fn from_cwd(cwd: Option<PathBuf>) -> Self {
        Self {
            files: IndexVec::default(),
            path_cache: FxHashMap::default(),
            header_table: HeaderTable::default(),
            cwd,
        }
    }

    /// Looks up a file based on the provided path in the `path_cache`, returning its
    /// [`FileId`] handle.
    ///
    /// If the file wasn't already loaded (a cache miss), returns [`Option::None`].
    pub fn lookup_file(&self, path: impl AsRef<Path>) -> Option<FileId> {
        let path = path.as_ref();
        if let Some(&id) = self.path_cache.get(path) {
            return Some(id);
        }

        let canon_path = self.resolve_canonical_path(path).ok()?;
        self.path_cache.get(canon_path.as_path()).copied()
    }

    fn lookup_disk_cached(&self, path: &Path) -> Option<FileId> {
        let &id = self.path_cache.get(path)?;
        assert!(
            self.files[id].canonical_path.is_some(),
            "ICE: trying to load a virtual buffer as a disk-backed file"
        );
        Some(id)
    }

    /// Loads a `.cr` file from disk into View A, deduplicating by canonical path.
    ///
    /// If the same physical file was already loaded via a different relative path,
    /// returns the existing [`FileId`] without re-reading disk and caches `path`
    /// for future fast-path lookups. Raw bytes (including `\r\n` line endings) are
    /// preserved untouched. Saved display path is normalized relative to `self.cwd`,
    /// falling back to the canonical path.
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if `path` cannot be canonicalized or read as valid
    /// UTF-8, or [`io::ErrorKind::FileTooLarge`] if the file exceeds 4 GiB.
    ///
    /// # Panics
    ///
    /// Panics if specified path hits a cached virtual buffer.
    pub fn load_file(&mut self, path: impl AsRef<Path>) -> io::Result<FileId> {
        let path = path.as_ref();

        if let Some(id) = self.lookup_disk_cached(path) {
            return Ok(id);
        }

        let canon_path = self.resolve_canonical_path(path)?;
        if let Some(id) = self.lookup_disk_cached(canon_path.as_path()) {
            self.path_cache.insert(Rc::from(path), id);
            return Ok(id);
        }

        let canonical_path: Rc<Path> = Rc::from(canon_path);
        let resolved_display_path = self
            .cwd
            .as_ref()
            .and_then(|cwd| canonical_path.strip_prefix(cwd).ok())
            .map_or_else(|| canonical_path.clone(), Rc::from);
        assert!(
            !self.path_cache.contains_key(&resolved_display_path),
            "ICE: disk file display path collides with an existing virtual buffer"
        );

        let metadata = fs::metadata(&canonical_path)?;
        if metadata.len() > u64::from(u32::MAX) {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "source file exceeds 4 GiB limit",
            ));
        }
        let src = fs::read_to_string(&canonical_path)?;
        if src.len() > u32::MAX as usize {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "source file exceeds 4 GiB limit",
            ));
        }

        let source_file = SourceFile::new(
            resolved_display_path.clone(),
            Some(canonical_path.clone()),
            src,
        );

        let id = self.files.push(source_file);
        self.path_cache.insert(canonical_path, id);
        self.path_cache.entry(resolved_display_path).or_insert(id);
        if !self.path_cache.contains_key(path) {
            self.path_cache.insert(Rc::from(path), id);
        }

        Ok(id)
    }

    /// Loads a virtual buffer into View A, deduplicating by provided display path.
    ///
    /// If the same virtual buffer was already loaded via the provided display path,
    /// returns the existing [`FileId`]. Provided buffer source bytes (including `\r\n`
    /// line endings) are preserved untouched.
    ///
    /// # Panics
    ///
    /// Panics if specified path hits a cached disk-backed file or if the virtual
    /// buffer exceeds 4 GiB. Also panics if the provided buffer source bytes are
    /// different from the cached virtual buffer under the same path.
    pub fn add_virtual(
        &mut self,
        display_path: impl AsRef<Path>,
        src: impl Into<String>,
    ) -> FileId {
        let display_path = display_path.as_ref();
        let src = src.into();

        if let Some(&id) = self.path_cache.get(display_path) {
            let virtual_file = self
                .files
                .get(id)
                .expect("ICE: source map is de-synchronized");
            assert!(
                virtual_file.canonical_path.is_none(),
                "ICE: trying to load a disk-backed file as a virtual buffer"
            );
            assert!(
                src == virtual_file.src,
                "ICE: trying to add a loaded virtual buffer with different content"
            );
            return id;
        }

        let display_path: Rc<Path> = Rc::from(display_path);
        assert!(
            u32::try_from(src.len()).is_ok(),
            "ICE: too big virtual buffer - supporting at most 4 GiB"
        );
        let source_file = SourceFile::new(display_path.clone(), None, src);

        let id = self.files.push(source_file);
        self.path_cache.insert(display_path, id);
        id
    }

    /// Returns the View A [`ByteSpan`] of 1-based `line`, including trailing line endings.
    ///
    /// Returns `None` if `line == 0` or `line > file.line_count()`.
    #[must_use]
    pub fn line_span_raw(&self, file_id: FileId, line: u32) -> Option<ByteSpan> {
        Some(ByteSpan::from_usize(
            file_id,
            self.files[file_id].line_range_raw(line as usize)?,
        ))
    }

    /// Returns the View A [`ByteSpan`] of 1-based `line`, excluding any trailing
    /// `\r\n` or `\n`.
    ///
    /// Returns `None` if `line == 0` or `line > file.line_count()`.
    #[must_use]
    pub fn line_span_content(&self, file_id: FileId, line: u32) -> Option<ByteSpan> {
        Some(ByteSpan::from_usize(
            file_id,
            self.files[file_id].line_range_content(line as usize)?,
        ))
    }

    /// Computes the 1-based line and column indices for the provided byte offset.
    ///
    /// For more information, see [`SourceFile::line_col`].
    #[must_use]
    pub fn line_col(&self, file_id: FileId, byte_offset: u32) -> LineCol {
        self.files[file_id].line_col(byte_offset)
    }

    #[must_use]
    pub fn slice(&self, span: ByteSpan) -> &str {
        &self.files[span.file_id].src[span.range()]
    }

    /// Resolves a preprocessed `# <line> "<path>"` linemarker into a [`SourceOrigin`].
    ///
    /// Expects `path` to already have C string escapes decoded by the lexer.
    /// Resolution checks loaded `.cr` display paths first, then synthetic `<...>`
    /// markers, cached headers, canonical `.cr` paths, and finally registers
    /// an external header. Repeated hits merge `is_system` monotonically.
    pub fn resolve_linemarker(
        &mut self,
        line: u32,
        path_str: &str,
        is_system: bool,
    ) -> SourceOrigin {
        let path = Path::new(path_str);

        if let Some(&id) = self.path_cache.get(path) {
            return SourceOrigin::CrustFile { id, line };
        }

        if path_str.starts_with('<') && path_str.ends_with('>') {
            let id = self.header_table.load(path, false, true);
            return SourceOrigin::IncludedHeader { id, line };
        }

        if let Some(id) = self.header_table.lookup(path) {
            self.header_table.headers[id].is_system |= is_system;
            return SourceOrigin::IncludedHeader { id, line };
        }

        if let Ok(canon_path) = self.resolve_canonical_path(path)
            && let Some(&id) = self.path_cache.get(canon_path.as_path())
        {
            self.path_cache.insert(Rc::from(path), id);
            return SourceOrigin::CrustFile { id, line };
        }

        let id = self.header_table.load(path, is_system, false);
        SourceOrigin::IncludedHeader { id, line }
    }

    fn resolve_canonical_path(&self, path: impl AsRef<Path>) -> io::Result<PathBuf> {
        let path = path.as_ref();
        if path.is_relative()
            && let Some(cwd) = self.cwd.as_ref()
        {
            fs::canonicalize(cwd.join(path))
        } else {
            fs::canonicalize(path)
        }
    }

    #[must_use]
    pub fn file(&self, id: FileId) -> &SourceFile {
        &self.files[id]
    }

    pub fn iter_files(&self) -> Iter<'_, SourceFile> {
        self.files.iter()
    }

    pub fn iter_files_enumerated(&self) -> impl ExactSizeIterator<Item = (FileId, &SourceFile)> {
        self.files.iter_enumerated()
    }

    #[must_use]
    pub fn header(&self, id: HeaderId) -> &HeaderInfo {
        &self.header_table.headers[id]
    }

    pub fn iter_headers(&self) -> Iter<'_, HeaderInfo> {
        self.header_table.headers.iter()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::Path;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn empty_file_line_queries() {
        let mut sm = SourceMap::new();
        let id = sm.add_virtual("empty.cr", "");

        assert_eq!(sm.file(id).line_count(), 0);
        assert_eq!(sm.file(id).src(), "");
        assert_eq!(sm.line_span_raw(id, 0), None);
        assert_eq!(sm.line_span_raw(id, 1), None);
        assert_eq!(sm.line_span_content(id, 0), None);
        assert_eq!(sm.line_span_content(id, 1), None);
        assert_eq!(sm.line_col(id, 0), LineCol { line: 1, col: 1 });
        assert_eq!(sm.line_col(id, 42), LineCol { line: 1, col: 1 });
    }

    #[test]
    fn single_line_without_newline() {
        let mut sm = SourceMap::new();
        let id = sm.add_virtual("single.cr", "abc");

        assert_eq!(sm.file(id).line_count(), 1);
        assert_eq!(sm.line_span_raw(id, 0), None);
        assert_eq!(sm.line_span_raw(id, 2), None);

        let raw = sm.line_span_raw(id, 1).unwrap();
        let content = sm.line_span_content(id, 1).unwrap();
        assert_eq!(raw, ByteSpan::new(id, 0..3));
        assert_eq!(content, ByteSpan::new(id, 0..3));
        assert_eq!(sm.slice(raw), "abc");
        assert_eq!(sm.slice(content), "abc");
    }

    #[test]
    fn single_newline_only() {
        let mut sm = SourceMap::new();
        let id = sm.add_virtual("nl.cr", "\n");

        assert_eq!(sm.file(id).line_count(), 1);

        let raw = sm.line_span_raw(id, 1).unwrap();
        let content = sm.line_span_content(id, 1).unwrap();
        assert_eq!(sm.slice(raw), "\n");
        assert_eq!(sm.slice(content), "");
        assert_eq!(sm.line_span_raw(id, 2), None);
        assert_eq!(sm.line_span_content(id, 2), None);
    }

    #[test]
    fn trailing_newline_does_not_create_phantom_line() {
        let mut sm = SourceMap::new();
        let id = sm.add_virtual("lines.cr", "a\nb\n");

        assert_eq!(sm.file(id).line_count(), 2);
        assert_eq!(sm.slice(sm.line_span_raw(id, 1).unwrap()), "a\n");
        assert_eq!(sm.slice(sm.line_span_content(id, 1).unwrap()), "a");
        assert_eq!(sm.slice(sm.line_span_raw(id, 2).unwrap()), "b\n");
        assert_eq!(sm.slice(sm.line_span_content(id, 2).unwrap()), "b");
        assert_eq!(sm.line_span_raw(id, 3), None);
        assert_eq!(sm.line_span_content(id, 3), None);
    }

    #[test]
    fn crlf_and_mixed_line_endings_preserved() {
        let src = "a\r\nb\nc\r\n";
        let mut sm = SourceMap::new();
        let id = sm.add_virtual("mixed.cr", src);

        assert_eq!(sm.file(id).src(), src);
        assert_eq!(sm.file(id).line_count(), 3);

        assert_eq!(sm.slice(sm.line_span_raw(id, 1).unwrap()), "a\r\n");
        assert_eq!(sm.slice(sm.line_span_content(id, 1).unwrap()), "a");

        assert_eq!(sm.slice(sm.line_span_raw(id, 2).unwrap()), "b\n");
        assert_eq!(sm.slice(sm.line_span_content(id, 2).unwrap()), "b");

        assert_eq!(sm.slice(sm.line_span_raw(id, 3).unwrap()), "c\r\n");
        assert_eq!(sm.slice(sm.line_span_content(id, 3).unwrap()), "c");
    }

    #[test]
    fn utf8_line_col_counts_scalars_and_clamps_eof() {
        // Byte layout: '/' (0), '/' (1), ' ' (2), 'č' (3..5), 'a' (5), 'u' (6), '\n' (7), 'x' (8)
        let mut sm = SourceMap::new();
        let id = sm.add_virtual("utf8.cr", "// čau\nx");

        assert_eq!(sm.file(id).line_count(), 2);
        assert_eq!(sm.slice(sm.line_span_content(id, 1).unwrap()), "// čau");
        assert_eq!(sm.slice(sm.line_span_content(id, 2).unwrap()), "x");

        assert_eq!(sm.line_col(id, 0), LineCol { line: 1, col: 1 });
        assert_eq!(sm.line_col(id, 3), LineCol { line: 1, col: 4 }); // start of 'č'
        assert_eq!(sm.line_col(id, 5), LineCol { line: 1, col: 5 }); // 'a' after 2-byte 'č'
        assert_eq!(sm.line_col(id, 6), LineCol { line: 1, col: 6 }); // 'u'
        assert_eq!(sm.line_col(id, 8), LineCol { line: 2, col: 1 }); // 'x'
        assert_eq!(sm.line_col(id, 9), LineCol { line: 2, col: 2 }); // exact EOF
        assert_eq!(sm.line_col(id, 999), LineCol { line: 2, col: 2 }); // clamped past EOF
    }

    #[test]
    fn load_file_deduplicates_and_normalizes_display_path() {
        let cwd_dir = TempDir::new().unwrap();
        let outside_dir = TempDir::new().unwrap();

        let sub_dir = cwd_dir.path().join("sub");
        fs::create_dir(&sub_dir).unwrap();

        let inside_path = sub_dir.join("a.cr");
        let outside_path = outside_dir.path().join("ext.cr");
        fs::write(&inside_path, "int x = 1;\r\n").unwrap();
        fs::write(&outside_path, "int y = 2;\n").unwrap();

        let canon_inside = fs::canonicalize(&inside_path).unwrap();
        let canon_outside = fs::canonicalize(&outside_path).unwrap();

        let mut sm = SourceMap::with_cwd(cwd_dir.path());

        let id1 = sm.load_file("sub/a.cr").unwrap();
        let id2 = sm.load_file("sub/../sub/a.cr").unwrap();
        let id3 = sm.load_file(&canon_inside).unwrap();

        assert_eq!(id1, id2);
        assert_eq!(id1, id3);
        assert_eq!(sm.iter_files().count(), 1);
        assert_eq!(sm.file(id1).display_path(), Path::new("sub/a.cr"));
        assert_eq!(sm.file(id1).canonical_path(), Some(canon_inside.as_path()));
        assert_eq!(sm.file(id1).src(), "int x = 1;\r\n");

        // File outside cwd falls back to its canonical path for display_path.
        let ext_id = sm.load_file(&outside_path).unwrap();
        assert_ne!(id1, ext_id);
        assert_eq!(sm.file(ext_id).display_path(), canon_outside.as_path());
        assert_eq!(
            sm.file(ext_id).canonical_path(),
            Some(canon_outside.as_path())
        );

        // lookup_file hits cached paths, uncached alternate paths, and misses cleanly.
        assert_eq!(sm.lookup_file("sub/a.cr"), Some(id1));
        assert_eq!(sm.lookup_file("./sub/a.cr"), Some(id1));
        assert_eq!(sm.lookup_file("missing.cr"), None);

        let err = sm.load_file("missing.cr").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);

        // iter_files_enumerated preserves registration order and ExactSizeIterator length.
        let enumerated = sm.iter_files_enumerated();
        assert_eq!(enumerated.len(), 2);
        let collected: Vec<FileId> = enumerated.map(|(id, _)| id).collect();
        assert_eq!(collected, vec![id1, ext_id]);
    }

    #[test]
    fn virtual_file_idempotency_and_metadata() {
        let mut sm = SourceMap::new();
        let id1 = sm.add_virtual("<crust_prelude.cr>", "enum Option {}\r\n");
        let id2 = sm.add_virtual("<crust_prelude.cr>", "enum Option {}\r\n");

        assert_eq!(id1, id2);
        assert_eq!(sm.iter_files().count(), 1);
        assert_eq!(sm.file(id1).display_path(), Path::new("<crust_prelude.cr>"));
        assert_eq!(sm.file(id1).canonical_path(), None);
        assert_eq!(sm.file(id1).src(), "enum Option {}\r\n");
        assert_eq!(sm.lookup_file("<crust_prelude.cr>"), Some(id1));
    }

    #[test]
    #[should_panic(expected = "different content")]
    fn add_virtual_with_different_content_panics() {
        let mut sm = SourceMap::new();
        sm.add_virtual("v.cr", "int a;");
        sm.add_virtual("v.cr", "int b;");
    }

    #[test]
    #[should_panic(expected = "virtual buffer as a disk-backed file")]
    fn load_file_hitting_virtual_cache_panics() {
        let mut sm = SourceMap::new();
        sm.add_virtual("v.cr", "int a;");
        let _ = sm.load_file("v.cr");
    }

    #[test]
    #[should_panic(expected = "collides with an existing virtual buffer")]
    fn load_file_display_path_colliding_with_virtual_panics() {
        let cwd_dir = TempDir::new().unwrap();
        let sub_dir = cwd_dir.path().join("sub");
        fs::create_dir(&sub_dir).unwrap();
        fs::write(sub_dir.join("a.cr"), "int a;").unwrap();

        let mut sm = SourceMap::with_cwd(cwd_dir.path());
        sm.add_virtual("sub/a.cr", "virtual");
        // Bypass direct cache hit with "./sub/a.cr" so canonicalized display_ref collides.
        let _ = sm.load_file("./sub/a.cr");
    }

    #[test]
    #[should_panic(expected = "disk-backed file as a virtual buffer")]
    fn add_virtual_colliding_with_disk_file_panics() {
        let cwd_dir = TempDir::new().unwrap();
        fs::write(cwd_dir.path().join("a.cr"), "int a;").unwrap();

        let mut sm = SourceMap::with_cwd(cwd_dir.path());
        sm.load_file("a.cr").unwrap();
        sm.add_virtual("a.cr", "int a;");
    }

    #[test]
    fn resolve_linemarker_provenance_and_header_table() {
        let cwd_dir = TempDir::new().unwrap();
        let sub_dir = cwd_dir.path().join("sub");
        fs::create_dir(&sub_dir).unwrap();
        let file_path = sub_dir.join("main.cr");
        fs::write(&file_path, "int main(void) { return 0; }\n").unwrap();
        let canon_str = fs::canonicalize(&file_path)
            .unwrap()
            .to_string_lossy()
            .into_owned();

        let mut sm = SourceMap::with_cwd(cwd_dir.path());
        let prelude_id = sm.add_virtual("<crust_prelude.cr>", "");
        let main_id = sm.load_file("sub/main.cr").unwrap();

        // Virtual file with `<...>` name resolves as CrustFile, not synthetic header.
        assert_eq!(
            sm.resolve_linemarker(5, "<crust_prelude.cr>", false),
            SourceOrigin::CrustFile {
                id: prelude_id,
                line: 5,
            }
        );

        // Synthetic compiler marker resolves as synthetic IncludedHeader.
        let SourceOrigin::IncludedHeader {
            id: builtin_id,
            line: builtin_line,
        } = sm.resolve_linemarker(0, "<built-in>", false)
        else {
            panic!("expected IncludedHeader for <built-in>");
        };
        assert_eq!(builtin_line, 0);
        assert_eq!(sm.header(builtin_id).path(), Path::new("<built-in>"));
        assert!(sm.header(builtin_id).is_synthetic());
        assert!(!sm.header(builtin_id).is_system());

        // Disk `.cr` file resolves via display path, uncached relative path, and canonical path.
        assert_eq!(
            sm.resolve_linemarker(10, "sub/main.cr", false),
            SourceOrigin::CrustFile {
                id: main_id,
                line: 10,
            }
        );
        assert_eq!(
            sm.resolve_linemarker(11, "./sub/main.cr", false),
            SourceOrigin::CrustFile {
                id: main_id,
                line: 11,
            }
        );
        assert_eq!(
            sm.resolve_linemarker(12, &canon_str, false),
            SourceOrigin::CrustFile {
                id: main_id,
                line: 12,
            }
        );

        // External headers deduplicate and merge `is_system` monotonically.
        let SourceOrigin::IncludedHeader {
            id: stdio_id,
            line: stdio_line,
        } = sm.resolve_linemarker(1, "/usr/include/stdio.h", false)
        else {
            panic!("expected IncludedHeader for stdio.h");
        };
        assert_eq!(stdio_line, 1);
        assert!(!sm.header(stdio_id).is_system());
        assert!(!sm.header(stdio_id).is_synthetic());

        assert_eq!(
            sm.resolve_linemarker(2, "/usr/include/stdio.h", true),
            SourceOrigin::IncludedHeader {
                id: stdio_id,
                line: 2,
            }
        );
        assert!(sm.header(stdio_id).is_system());

        // Subsequent non-system linemarker must not clear `is_system`.
        assert_eq!(
            sm.resolve_linemarker(3, "/usr/include/stdio.h", false),
            SourceOrigin::IncludedHeader {
                id: stdio_id,
                line: 3,
            }
        );
        assert!(sm.header(stdio_id).is_system());

        let SourceOrigin::IncludedHeader { id: legacy_id, .. } =
            sm.resolve_linemarker(7, "legacy.h", false)
        else {
            panic!("expected IncludedHeader for legacy.h");
        };
        assert_ne!(stdio_id, legacy_id);

        // iter_headers preserves deterministic registration order.
        let header_paths: Vec<&Path> = sm.iter_headers().map(HeaderInfo::path).collect();
        assert_eq!(
            header_paths,
            vec![
                Path::new("<built-in>"),
                Path::new("/usr/include/stdio.h"),
                Path::new("legacy.h"),
            ]
        );
    }
}
