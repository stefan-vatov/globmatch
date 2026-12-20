use std::{iter::Peekable, ops::RangeInclusive};

use crate::CompileError;

pub(crate) mod brace;
mod matcher;

/// Controls case sensitivity and wildcard matching of dot-prefixed components.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MatchOptions {
    /// Whether to treat ASCII letters of opposite case as equivalent.
    pub ascii_case_insensitive: bool,
    /// Whether wildcards may match path components beginning with a dot.
    pub match_leading_dot: bool,
}

impl Default for MatchOptions {
    /// Uses case-sensitive matching and allows wildcards to match leading dots.
    fn default() -> Self {
        Self {
            ascii_case_insensitive: false,
            match_leading_dot: true,
        }
    }
}

#[derive(Debug)]
pub(crate) struct CompiledPattern {
    segments: Vec<Segment>,
}

#[derive(Debug)]
enum Segment {
    GlobStar,
    Tokens(Vec<Token>),
}

#[derive(Clone, Debug)]
enum Token {
    Literal(char),
    Star,
    Any,
    AnyByte,
    Class(CharacterClass),
}

#[derive(Clone, Debug)]
struct CharacterClass {
    negated: bool,
    ranges: Vec<RangeInclusive<char>>,
}

impl CompiledPattern {
    /// Compiles a pattern using the same separator normalization as paths.
    /// Error offsets refer to the original pattern, before normalization.
    pub(crate) fn compile(pattern: &str) -> Result<Self, CompileError> {
        Self::compile_at(pattern, 0, false)
    }

    pub(crate) fn compile_gitignore(pattern: &str, start: usize) -> Result<Self, CompileError> {
        let mut compiled = Self::compile_at(pattern, start, true)?;
        if matches!(compiled.segments.as_slice(), [_, .., Segment::GlobStar]) {
            // A terminal /** in an ignore rule requires at least one descendant.
            compiled.segments.push(Segment::Tokens(vec![Token::Star]));
        }
        Ok(compiled)
    }

    fn compile_at(pattern: &str, start: usize, gitignore: bool) -> Result<Self, CompileError> {
        let mut chars = pattern
            .char_indices()
            .map(|(offset, ch)| (start + offset, ch))
            .peekable();
        let mut builder = PatternBuilder {
            gitignore,
            ..PatternBuilder::default()
        };
        while let Some((offset, ch)) = chars.next() {
            builder.push(parse_token(&mut chars, offset, ch)?);
        }
        Ok(builder.finish())
    }
}

#[derive(Default)]
struct PatternBuilder {
    segments: Vec<Segment>,
    tokens: Vec<Token>,
    gitignore: bool,
}

impl PatternBuilder {
    fn push(&mut self, token: Token) {
        match token {
            Token::Literal('/') => self.finish_segment(),
            Token::Any if self.gitignore => self.tokens.push(Token::AnyByte),
            token => self.tokens.push(token),
        }
    }

    fn finish(mut self) -> CompiledPattern {
        self.finish_segment();
        CompiledPattern {
            segments: self.segments,
        }
    }

    fn finish_segment(&mut self) {
        match self.tokens.as_slice() {
            // Ignore rules retain empty components, which normalized paths lack.
            [] if self.gitignore => self.segments.push(Segment::Tokens(Vec::new())),
            [] => {}
            [Token::Star, Token::Star] => {
                self.segments.push(Segment::GlobStar);
                self.tokens.clear();
            }
            _ => self
                .segments
                .push(Segment::Tokens(std::mem::take(&mut self.tokens))),
        }
    }
}

fn parse_token(
    chars: &mut Peekable<impl Iterator<Item = (usize, char)>>,
    offset: usize,
    ch: char,
) -> Result<Token, CompileError> {
    Ok(match ch {
        '*' => Token::Star,
        '?' => Token::Any,
        '[' => Token::Class(parse_class(chars, offset)?),
        '\\' => Token::Literal(escaped_char(chars, offset)?),
        literal => Token::Literal(literal),
    })
}

fn escaped_char(
    chars: &mut Peekable<impl Iterator<Item = (usize, char)>>,
    offset: usize,
) -> Result<char, CompileError> {
    chars
        .next()
        .map(|(_, ch)| ch)
        .ok_or(CompileError::InvalidEscape { offset })
}

fn parse_class(
    chars: &mut Peekable<impl Iterator<Item = (usize, char)>>,
    opening_offset: usize,
) -> Result<CharacterClass, CompileError> {
    let negated = chars.next_if(|&(_, ch)| matches!(ch, '!' | '^')).is_some();
    let mut atoms = Vec::new();
    while let Some((offset, ch)) = chars.next() {
        match ch {
            ']' if !atoms.is_empty() => {
                return Ok(CharacterClass {
                    negated,
                    ranges: class_ranges(&atoms)?,
                });
            }
            '\\' => atoms.push((escaped_char(chars, offset)?, None)),
            '-' => atoms.push(('-', Some(offset))),
            literal => atoms.push((literal, None)),
        }
    }
    Err(CompileError::UnclosedBracket {
        offset: opening_offset,
    })
}

// Only unescaped hyphens have offsets and can act as range separators.
fn class_ranges(
    mut atoms: &[(char, Option<usize>)],
) -> Result<Vec<RangeInclusive<char>>, CompileError> {
    let mut ranges = Vec::new();
    while let [(start, _), rest @ ..] = atoms {
        match rest {
            [('-', Some(offset)), (end, _), rest @ ..] => {
                if start > end {
                    return Err(CompileError::ReversedRange { offset: *offset });
                }
                ranges.push(*start..=*end);
                atoms = rest;
            }
            _ => {
                ranges.push(*start..=*start);
                atoms = rest;
            }
        }
    }
    Ok(ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_original_byte_offsets() {
        let cases = [
            ("[", CompileError::UnclosedBracket { offset: 0 }),
            ("///é//[]", CompileError::UnclosedBracket { offset: 7 }),
            ("🦀/[abc\\]", CompileError::UnclosedBracket { offset: 5 }),
            ("[z-a", CompileError::UnclosedBracket { offset: 0 }),
            ("[z-a]", CompileError::ReversedRange { offset: 2 }),
            ("é/[β-α]", CompileError::ReversedRange { offset: 6 }),
            (
                "//[\u{10ffff}-\0]",
                CompileError::ReversedRange { offset: 7 },
            ),
            ("[a-z][!9-0]", CompileError::ReversedRange { offset: 8 }),
            ("é/\\", CompileError::InvalidEscape { offset: 3 }),
            ("[a\\", CompileError::InvalidEscape { offset: 2 }),
        ];

        for (pattern, error) in cases {
            assert_eq!(
                CompiledPattern::compile(pattern).err(),
                Some(error),
                "{pattern:?}"
            );
        }
    }
}
