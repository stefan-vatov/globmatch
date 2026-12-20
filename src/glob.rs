use crate::{
    CompileError, MatchOptions, normalize_path,
    pattern::{CompiledPattern, brace},
};

/// Maximum number of alternatives produced by one input pattern.
///
/// The fixed limit includes nested and adjacent brace groups, empty
/// alternatives, and repeated alternatives.
pub const BRACE_EXPANSION_LIMIT: usize = 1024;

/// A glob pattern compiled for reuse across paths.
#[derive(Debug)]
pub struct Glob {
    alternatives: Vec<CompiledPattern>,
}

impl Glob {
    /// Compiles a glob with wildcards, bracket classes, escapes, and brace alternation.
    ///
    /// Brace groups can nest and can contain empty alternatives. Balanced braces
    /// without a top-level comma are literal. Escape braces with a backslash to
    /// use them individually as literals. Brace syntax applies outside bracket
    /// classes.
    ///
    /// # Errors
    ///
    /// Returns a byte-indexed error for malformed syntax or if the pattern
    /// expands to more than [`BRACE_EXPANSION_LIMIT`] alternatives.
    ///
    /// # Examples
    ///
    /// ```
    /// use globmatch::Glob;
    ///
    /// let glob = Glob::compile("src/**/*.{rs,{toml,json}}")?;
    /// assert!(glob.is_match("src/lib.rs"));
    /// assert!(glob.is_match("src/config/default.toml"));
    /// assert!(!glob.is_match("src/README.md"));
    /// # Ok::<(), globmatch::CompileError>(())
    /// ```
    pub fn compile(pattern: &str) -> Result<Self, CompileError> {
        Ok(Self {
            alternatives: brace::compile(pattern)?,
        })
    }

    /// Tests a complete path with the default [`MatchOptions`].
    pub fn is_match(&self, path: &str) -> bool {
        self.is_match_with_options(path, MatchOptions::default())
    }

    /// Tests a complete path with explicit options after POSIX separator normalization.
    pub fn is_match_with_options(&self, path: &str, options: MatchOptions) -> bool {
        self.matches_normalized(&normalize_path(path), options)
    }

    fn matches_normalized(&self, path: &str, options: MatchOptions) -> bool {
        self.alternatives
            .iter()
            .any(|pattern| pattern.matches_normalized(path, options))
    }
}

/// A collection of glob patterns that matches when any member matches.
#[derive(Debug)]
pub struct GlobSet {
    globs: Vec<Glob>,
}

impl GlobSet {
    /// Compiles patterns in input order. An empty collection matches no paths.
    ///
    /// # Errors
    ///
    /// Returns the first invalid pattern's [`CompileError`], with a byte offset
    /// relative to that pattern. The expansion limit applies to each pattern.
    ///
    /// # Examples
    ///
    /// ```
    /// use globmatch::GlobSet;
    ///
    /// let set = GlobSet::compile(["src/**", "*.{toml,json}"])?;
    /// assert!(set.is_match("src/lib.rs"));
    /// assert!(set.is_match("Cargo.toml"));
    /// # Ok::<(), globmatch::CompileError>(())
    /// ```
    pub fn compile(
        patterns: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<Self, CompileError> {
        let globs = patterns
            .into_iter()
            .map(|pattern| Glob::compile(pattern.as_ref()))
            .collect::<Result<_, _>>()?;
        Ok(Self { globs })
    }

    /// Tests a complete path with the default [`MatchOptions`].
    pub fn is_match(&self, path: &str) -> bool {
        self.is_match_with_options(path, MatchOptions::default())
    }

    /// Tests a complete path with explicit options after POSIX separator normalization.
    pub fn is_match_with_options(&self, path: &str, options: MatchOptions) -> bool {
        let path = normalize_path(path);
        self.globs
            .iter()
            .any(|glob| glob.matches_normalized(&path, options))
    }
}
