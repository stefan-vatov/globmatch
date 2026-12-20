use std::{error::Error, fmt};

use crate::{CompileError, MatchOptions, normalize_path, pattern::CompiledPattern};

/// The kind of path supplied when evaluating directory-only rules.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathKind {
    /// A file or other non-directory entry.
    File,
    /// A directory.
    Directory,
}

/// The decision made by a matching rule.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IgnoreAction {
    /// Exclude the matching path.
    Ignore,
    /// Include the matching path through a negated rule.
    Include,
}

/// The winning ignore rule for a path or its first ignored ancestor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct GitignoreMatch<'a> {
    /// The caller-supplied identifier of the rule file.
    pub source: &'a str,
    /// The rule file's normalized base directory relative to the ruleset root.
    pub base: &'a str,
    /// The rule's one-based line number within its source.
    pub line_number: usize,
    /// The original line text, excluding the line ending.
    pub rule: &'a str,
    /// The decision made by this rule.
    pub action: IgnoreAction,
}

/// A malformed rule with its source and line number.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct GitignoreError {
    /// The caller-supplied identifier of the rule file.
    pub source: String,
    /// The invalid rule's one-based line number within its source.
    pub line_number: usize,
    /// The syntax error with a zero-based byte offset in the original line.
    pub error: CompileError,
}

impl fmt::Display for GitignoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.source, self.line_number, self.error)
    }
}

impl Error for GitignoreError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.error)
    }
}

/// An ordered collection of ignore rules evaluated against root-relative paths.
#[derive(Debug, Default)]
pub struct Gitignore {
    files: Vec<RuleFile>,
}

#[derive(Debug)]
struct RuleFile {
    source: String,
    base: String,
    rules: Vec<Rule>,
}

#[derive(Debug)]
struct Rule {
    line_number: usize,
    text: String,
    action: IgnoreAction,
    directory_only: bool,
    anchored: bool,
    pattern: CompiledPattern,
}

impl Gitignore {
    /// Compiles the contents of an ignore file at the ruleset root.
    ///
    /// The source identifier is used for provenance. Rules use case-sensitive
    /// matching and Git ignore syntax. A `?` matches one byte within a path
    /// component, and braces are literal.
    ///
    /// # Errors
    ///
    /// Returns the first malformed rule, with its source and line number.
    ///
    /// # Examples
    ///
    /// ```
    /// use globmatch::{Gitignore, IgnoreAction, PathKind};
    ///
    /// let ignore = Gitignore::compile(".gitignore", "target/\n!target/keep\n")?;
    /// let winning = ignore.matched("target/keep", PathKind::File);
    /// assert_eq!(winning.map(|rule| (rule.line_number, rule.action)),
    ///            Some((1, IgnoreAction::Ignore)));
    /// # Ok::<(), globmatch::GitignoreError>(())
    /// ```
    pub fn compile(source: &str, contents: &str) -> Result<Self, GitignoreError> {
        let mut ignore = Self::default();
        ignore.add_file(source, "", contents)?;
        Ok(ignore)
    }

    /// Appends a file's rules in line order after existing rules.
    ///
    /// The base is its root-relative directory and limits its scope to entries
    /// inside that directory. Use an empty base for root rules. Add files in
    /// precedence order, with later files winning within their scope.
    /// A UTF-8 BOM at the start of each file is skipped when parsing rules.
    ///
    /// # Errors
    ///
    /// Returns the first malformed rule and leaves the ruleset intact.
    pub fn add_file(
        &mut self,
        source: &str,
        base: &str,
        contents: &str,
    ) -> Result<(), GitignoreError> {
        let mut rules = Vec::new();
        for (index, line) in contents.lines().enumerate() {
            let line_number = index + 1;
            let rule = Rule::parse(line, line_number).map_err(|error| GitignoreError {
                source: source.to_owned(),
                line_number,
                error,
            })?;
            if let Some(rule) = rule {
                rules.push(rule);
            }
        }
        self.files.push(RuleFile {
            source: source.to_owned(),
            base: normalize_path(base).into_owned(),
            rules,
        });
        Ok(())
    }

    /// Returns the last matching rule, including explicit inclusion rules.
    ///
    /// Paths are normalized with [`normalize_path`]. An ignored directory's
    /// decision applies to all of its descendants. Evaluating the root itself
    /// returns [`None`].
    pub fn matched(&self, path: &str, kind: PathKind) -> Option<GitignoreMatch<'_>> {
        let path = normalize_path(path);
        if path.is_empty() {
            return None;
        }

        for (separator, _) in path.match_indices('/') {
            let parent = path.get(..separator)?;
            if let Some(rule) = self
                .last_match(parent, PathKind::Directory)
                .filter(|rule| rule.action == IgnoreAction::Ignore)
            {
                return Some(rule);
            }
        }
        self.last_match(&path, kind)
    }

    /// Returns whether the path is excluded by the ruleset.
    pub fn is_ignored(&self, path: &str, kind: PathKind) -> bool {
        self.matched(path, kind)
            .is_some_and(|rule| rule.action == IgnoreAction::Ignore)
    }

    fn last_match(&self, path: &str, kind: PathKind) -> Option<GitignoreMatch<'_>> {
        for file in self.files.iter().rev() {
            let relative_path = if file.base.is_empty() {
                path
            } else if let Some(relative) = path
                .strip_prefix(&file.base)
                .and_then(|suffix| suffix.strip_prefix('/'))
            {
                relative
            } else {
                continue;
            };

            if let Some(rule) = file
                .rules
                .iter()
                .rev()
                .find(|rule| rule.matches(relative_path, kind))
            {
                return Some(GitignoreMatch {
                    source: &file.source,
                    base: &file.base,
                    line_number: rule.line_number,
                    rule: &rule.text,
                    action: rule.action,
                });
            }
        }
        None
    }
}

impl Rule {
    fn parse(line: &str, line_number: usize) -> Result<Option<Self>, CompileError> {
        let body = if line_number == 1 {
            line.strip_prefix('\u{feff}').unwrap_or(line)
        } else {
            line
        };
        if body.starts_with('#') {
            return Ok(None);
        }

        let bom_len = line.len() - body.len();
        let body = trim_unescaped_spaces(body);
        let (body, action) = match body.strip_prefix('!') {
            Some(body) => (body, IgnoreAction::Include),
            None => (body, IgnoreAction::Ignore),
        };
        let directory_only_stem = body.strip_suffix('/').filter(|stem| {
            stem.bytes()
                .rev()
                .take_while(|&byte| byte == b'\\')
                .count()
                .is_multiple_of(2)
        });
        let directory_only = directory_only_stem.is_some();
        let body = directory_only_stem.unwrap_or(body);
        let anchored = body.contains('/');
        let pattern = body.strip_prefix('/').unwrap_or(body);

        if pattern.is_empty() {
            return Ok(None);
        }

        let start = bom_len
            + usize::from(action == IgnoreAction::Include)
            + usize::from(body.starts_with('/'));
        Ok(Some(Self {
            line_number,
            text: line.to_owned(),
            action,
            directory_only,
            anchored,
            pattern: CompiledPattern::compile_gitignore(pattern, start)?,
        }))
    }

    fn matches(&self, path: &str, kind: PathKind) -> bool {
        if self.directory_only && kind != PathKind::Directory {
            return false;
        }

        let candidate = if self.anchored {
            path
        } else {
            path.rsplit_once('/').map_or(path, |(_, name)| name)
        };
        self.pattern
            .matches_normalized(candidate, MatchOptions::default())
    }
}

fn trim_unescaped_spaces(line: &str) -> &str {
    let mut end = 0;
    let mut escaped = false;
    for (offset, ch) in line.char_indices() {
        if escaped || ch != ' ' {
            end = offset + ch.len_utf8();
        }
        escaped = !escaped && ch == '\\';
    }
    line.get(..end).unwrap_or("")
}
