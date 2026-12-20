use std::{error::Error, fmt};

/// A compilation failure with a zero-based byte offset in the original pattern.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompileError {
    /// A bracket expression has no closing bracket.
    UnclosedBracket {
        /// The opening bracket's offset.
        offset: usize,
    },
    /// A bracket range ends before it starts.
    ReversedRange {
        /// The range separator's offset.
        offset: usize,
    },
    /// An escape sequence is invalid or incomplete.
    InvalidEscape {
        /// The backslash's offset.
        offset: usize,
    },
    /// A brace group has no closing brace.
    UnclosedBrace {
        /// The opening brace's offset.
        offset: usize,
    },
    /// A closing brace has no corresponding opening brace.
    UnexpectedClosingBrace {
        /// The closing brace's offset.
        offset: usize,
    },
    /// An expression would produce more expansions than allowed.
    ExpansionLimitExceeded {
        /// The offset where the expansion expression begins.
        offset: usize,
        /// The configured maximum number of expansions.
        limit: usize,
    },
}

impl CompileError {
    /// Returns the zero-based byte offset in the original pattern.
    pub const fn offset(&self) -> usize {
        match *self {
            Self::UnclosedBracket { offset }
            | Self::ReversedRange { offset }
            | Self::InvalidEscape { offset }
            | Self::UnclosedBrace { offset }
            | Self::UnexpectedClosingBrace { offset }
            | Self::ExpansionLimitExceeded { offset, .. } => offset,
        }
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::UnclosedBracket { offset } => write!(f, "unclosed bracket at byte {offset}"),
            Self::ReversedRange { offset } => write!(f, "reversed range at byte {offset}"),
            Self::InvalidEscape { offset } => write!(f, "invalid escape at byte {offset}"),
            Self::UnclosedBrace { offset } => write!(f, "unclosed brace at byte {offset}"),
            Self::UnexpectedClosingBrace { offset } => {
                write!(f, "unexpected closing brace at byte {offset}")
            }
            Self::ExpansionLimitExceeded { offset, limit } => {
                write!(f, "expansion limit of {limit} exceeded at byte {offset}")
            }
        }
    }
}

impl Error for CompileError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_include_the_original_byte_offset() {
        let prefix = "é/";
        let cases = [
            (
                CompileError::UnclosedBracket {
                    offset: prefix.len(),
                },
                3,
                "unclosed bracket at byte 3",
            ),
            (
                CompileError::ReversedRange { offset: 4 },
                4,
                "reversed range at byte 4",
            ),
            (
                CompileError::InvalidEscape { offset: 0 },
                0,
                "invalid escape at byte 0",
            ),
            (
                CompileError::ExpansionLimitExceeded {
                    offset: 5,
                    limit: 16,
                },
                5,
                "expansion limit of 16 exceeded at byte 5",
            ),
        ];

        for (error, offset, message) in cases {
            assert_eq!(error.offset(), offset);
            let error: &dyn Error = &error;
            assert_eq!(error.to_string(), message);
        }
    }

    #[test]
    fn formats_diagnostics_at_the_integer_limit() {
        let limit = usize::MAX;
        let error = CompileError::ExpansionLimitExceeded {
            offset: limit,
            limit,
        };

        assert_eq!(error.offset(), limit);
        assert_eq!(
            error.to_string(),
            format!("expansion limit of {limit} exceeded at byte {limit}")
        );
    }
}
