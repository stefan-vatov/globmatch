use super::{CompiledPattern, MatchOptions, Segment, Token};

impl CompiledPattern {
    /// Matches a complete path with normalized POSIX separators.
    ///
    /// Each pattern component visits each path component once. Token matching
    /// within a pair visits each token and byte pair once, scanning class
    /// ranges when needed. Total time is O(n*m) for path length n and
    /// source pattern length m, with O(n + m) working space.
    pub(crate) fn matches_normalized(&self, path: &str, options: MatchOptions) -> bool {
        Matcher::new(options).matches_path(self, path)
    }

    #[cfg(test)]
    fn is_match(&self, path: &str, options: MatchOptions) -> bool {
        self.matches_normalized(&crate::normalize_path(path), options)
    }
}

struct Matcher {
    options: MatchOptions,
    byte_prefixes: Vec<bool>,
    #[cfg(test)]
    cell_updates: usize,
}

impl Matcher {
    fn new(options: MatchOptions) -> Self {
        Self {
            options,
            byte_prefixes: Vec::new(),
            #[cfg(test)]
            cell_updates: 0,
        }
    }

    fn matches_path(&mut self, pattern: &CompiledPattern, path: &str) -> bool {
        let mut prefixes = vec![false; path.split('/').count() + 1];
        let [empty, component_prefixes @ ..] = prefixes.as_mut_slice() else {
            return false;
        };
        *empty = true;

        // Each row records which path prefixes the processed pattern components match.
        for segment in &pattern.segments {
            let mut diagonal = *empty;
            *empty &= matches!(segment, Segment::GlobStar);
            let mut left = *empty;

            for (prefix, component) in component_prefixes.iter_mut().zip(path.split('/')) {
                #[cfg(test)]
                {
                    self.cell_updates += 1;
                }
                let requires_dot = !self.options.match_leading_dot && component.starts_with('.');
                let next = match segment {
                    // Skip the globstar or extend its match by one component.
                    Segment::GlobStar => *prefix || (left && !requires_dot),
                    Segment::Tokens(tokens) => {
                        diagonal
                            && (!requires_dot
                                || matches!(tokens.first(), Some(Token::Literal('.'))))
                            && self.matches_component(tokens, component)
                    }
                };
                diagonal = *prefix;
                *prefix = next;
                left = next;
            }
        }

        // An empty path can match zero components or a component matching empty text.
        (path.is_empty() && *empty) || component_prefixes.last().copied().unwrap_or(false)
    }

    fn matches_component(&mut self, tokens: &[Token], component: &str) -> bool {
        self.byte_prefixes.clear();
        self.byte_prefixes.resize(component.len() + 1, false);
        let [empty, prefixes @ ..] = self.byte_prefixes.as_mut_slice() else {
            return false;
        };
        *empty = true;
        let alternate = |ch: char| match ch {
            'A'..='Z' if self.options.ascii_case_insensitive => ch.to_ascii_lowercase(),
            'a'..='z' if self.options.ascii_case_insensitive => ch.to_ascii_uppercase(),
            _ => ch,
        };

        // Each row records which byte prefixes match the processed tokens.
        for token in tokens {
            #[cfg(test)]
            {
                self.cell_updates += component.len();
            }
            let mut previous = *empty;
            *empty &= matches!(token, Token::Star);
            match token {
                Token::Star => {
                    // A star can stop at any byte offset for the following token.
                    for prefix in &mut *prefixes {
                        previous |= *prefix;
                        *prefix = previous;
                    }
                }
                Token::AnyByte => {
                    for prefix in &mut *prefixes {
                        previous = std::mem::replace(prefix, previous);
                    }
                }
                Token::Any => advance_scalars(prefixes, component, previous, |_| true),
                Token::Literal(literal) => advance_scalars(prefixes, component, previous, |ch| {
                    ch == *literal || alternate(ch) == *literal
                }),
                Token::Class(class) => advance_scalars(prefixes, component, previous, |ch| {
                    let alternate = alternate(ch);
                    class
                        .ranges
                        .iter()
                        .any(|range| range.contains(&ch) || range.contains(&alternate))
                        != class.negated
                }),
            }
        }

        prefixes.last().copied().unwrap_or(*empty)
    }
}

fn advance_scalars(
    prefixes: &mut [bool],
    component: &str,
    mut previous: bool,
    matches: impl Fn(char) -> bool,
) {
    let mut prefixes = prefixes.iter_mut();
    for ch in component.chars() {
        // A scalar token starts and ends at UTF-8 character boundaries.
        for interior in prefixes.by_ref().take(ch.len_utf8() - 1) {
            *interior = false;
        }
        let Some(prefix) = prefixes.next() else {
            return;
        };
        previous = std::mem::replace(prefix, previous && matches(ch));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CompileError;

    const CASE_SENSITIVE_WITH_DOTS: MatchOptions = MatchOptions {
        ascii_case_insensitive: false,
        match_leading_dot: true,
    };

    #[test]
    fn matches_wildcards_and_normalized_components() -> Result<(), CompileError> {
        let cases = [
            ("", "", true),
            ("", "///", true),
            ("", "a", false),
            ("*", "", true),
            ("**/*", "///", true),
            ("*/**/*", "///", false),
            ("?", "", false),
            ("ab*cd", "abcd", true),
            ("ab*cd", "ab123cd", true),
            ("ab*cd", "ab/123cd", false),
            ("a?c", "a🦀c", true),
            ("a????c", "a🦀c", false),
            ("a?c", "a/c", false),
            ("a?c", "ac", false),
            ("a?c", "abbc", false),
            ("a", "ab", false),
            ("a", "ba", false),
            ("**", "", true),
            ("**", "a/b/c", true),
            ("**/a", "a", true),
            ("**/a", "x/y/a", true),
            ("**/a", "x/y/b", false),
            ("a/**/b", "a/b", true),
            ("a/**/b", "a/x/y/b", true),
            ("a/**/b", "a/x/y/b/c", false),
            ("a/**", "a", true),
            ("a/**", "a/x/y", true),
            ("a/**", "ab/x/y", false),
            ("a/**b/c", "a/xb/c", true),
            ("a/**b/c", "a/x/b/c", false),
            ("a/***/b", "a/b", false),
            ("a/***/b", "a/x/b", true),
            ("a/***/b", "a/x/y/b", false),
            ("///a//**///b/", "//a///x//b/", true),
            ("*/*", "//x//", false),
        ];

        for (pattern, path, expected) in cases {
            let compiled = CompiledPattern::compile(pattern)?;
            assert_eq!(
                compiled.is_match(path, CASE_SENSITIVE_WITH_DOTS),
                expected,
                "{pattern:?} on {path:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn matches_classes_and_quoted_characters() -> Result<(), CompileError> {
        let cases = [
            ("[abc]", "b", true),
            ("[abc]", "ab", false),
            ("[abc]", "d", false),
            ("[a-z]", "a", true),
            ("[a-z]", "z", true),
            ("[a-z]", "Z", false),
            ("[α-δ]", "γ", true),
            ("[\0-\u{10ffff}]", "\0", true),
            ("[\0-\u{10ffff}]", "\u{10ffff}", true),
            ("[!\0-\u{10ffff}]", "\u{10ffff}", false),
            ("[\u{d7ff}-\u{e000}]", "\u{e000}", true),
            ("[\u{d7ff}-\u{e000}]", "\u{e001}", false),
            ("[!a-z]", "0", true),
            ("[!a-z]", "z", false),
            ("[^a-z]", "0", true),
            ("[^a-z]", "z", false),
            ("[]a]", "]", true),
            ("[]a]", "a", true),
            ("[!]]", "a", true),
            ("[!]]", "]", false),
            ("[-az]", "-", true),
            ("[az-]", "-", true),
            ("[a-cx-z]", "y", true),
            ("[a-cx-z]", "d", false),
            ("[a/b]", "b", true),
            ("a[/]b", "a/b", false),
            ("a[!x]b", "a/b", false),
            (r"\*\?\[\]\\", "*?[]\\", true),
            (r"\**", "*xyz", true),
            (r"\**", "x/y", false),
            (r"[\]]", "]", true),
            (r"[a\-z]", "-", true),
            (r"[a\-z]", "m", false),
            (r"[\!\^]", "!", true),
            (r"[\!\^]", "^", true),
            (r"a\/b", "a/b", true),
        ];

        for (pattern, path, expected) in cases {
            let compiled = CompiledPattern::compile(pattern)?;
            assert_eq!(
                compiled.is_match(path, CASE_SENSITIVE_WITH_DOTS),
                expected,
                "{pattern:?} on {path:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn honors_explicit_case_and_leading_dot_options() -> Result<(), CompileError> {
        let cases = [
            ("Src/[A-Z].rs", "src/x.RS", true),
            ("[!a-z]", "Z", false),
            ("É", "é", false),
            ("*", ".a", false),
            ("?a", ".a", false),
            ("*.a", ".a", false),
            ("[.]a", ".a", false),
            (".*", ".a", true),
            (r"\.*", ".a", true),
            ("**/a", "x/.hidden/a", false),
            ("**/.hidden/a", "x/.hidden/a", true),
            ("**/a", "x/file.ext/a", true),
        ];

        for (pattern, path, expected) in cases {
            let compiled = CompiledPattern::compile(pattern)?;
            let options = MatchOptions {
                ascii_case_insensitive: true,
                match_leading_dot: false,
            };
            assert_eq!(
                compiled.is_match(path, options),
                expected,
                "{pattern:?} on {path:?}"
            );
        }

        assert!(!CompiledPattern::compile("A")?.is_match("a", CASE_SENSITIVE_WITH_DOTS));
        assert!(CompiledPattern::compile("**/*")?.is_match(".hidden/.a", CASE_SENSITIVE_WITH_DOTS));
        Ok(())
    }

    #[test]
    fn adversarial_globstars_visit_only_a_product_of_prefixes() -> Result<(), CompileError> {
        for globstars in [3, 9, 27] {
            let pattern = CompiledPattern::compile(&format!("{}a", "**/".repeat(globstars)))?;
            for components in [64, 256, 1024] {
                let prefix = "x/".repeat(components - 1);
                for (last, expected) in [('b', false), ('a', true)] {
                    let path = format!("{prefix}{last}");
                    let mut matcher = Matcher::new(CASE_SENSITIVE_WITH_DOTS);
                    assert_eq!(matcher.matches_path(&pattern, &path), expected);
                    // One path cell per pattern and path component pair, and
                    // one token cell per component for the final literal.
                    assert_eq!(matcher.cell_updates, (globstars + 2) * components);
                }
            }
        }
        Ok(())
    }
}
