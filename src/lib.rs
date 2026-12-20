//! In-memory POSIX glob matching and ordered Git ignore rules.

mod error;
mod gitignore;
mod glob;
mod path;
mod pattern;

pub use error::CompileError;
pub use gitignore::{Gitignore, GitignoreError, GitignoreMatch, IgnoreAction, PathKind};
pub use glob::{BRACE_EXPANSION_LIMIT, Glob, GlobSet};
pub use path::normalize_path;
pub use pattern::MatchOptions;
