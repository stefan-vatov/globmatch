use std::borrow::Cow;

/// Normalizes a path string for matching with POSIX `/` separators.
///
/// Leading and trailing separators are removed, and consecutive separators
/// become one `/`. An empty path or a path made up of separators becomes the
/// empty string. Components such as `.` and `..`, as well as backslashes, are
/// preserved literally.
pub fn normalize_path(path: &str) -> Cow<'_, str> {
    let path = path.trim_matches('/');
    if !path.contains("//") {
        return Cow::Borrowed(path);
    }

    let mut normalized = String::with_capacity(path.len());
    for component in path.split('/').filter(|component| !component.is_empty()) {
        if !normalized.is_empty() {
            normalized.push('/');
        }
        normalized.push_str(component);
    }
    Cow::Owned(normalized)
}

#[cfg(test)]
mod tests {
    use super::normalize_path;

    #[test]
    fn normalizes_posix_separators() {
        let cases = [
            ("", ""),
            ("/", ""),
            ("///", ""),
            ("src/lib.rs", "src/lib.rs"),
            ("//src/lib.rs", "src/lib.rs"),
            ("src/lib.rs//", "src/lib.rs"),
            ("src//lib.rs", "src/lib.rs"),
            ("///src//nested///lib.rs//", "src/nested/lib.rs"),
        ];

        for (input, expected) in cases {
            assert_eq!(normalize_path(input), expected);
        }
    }

    #[test]
    fn preserves_other_characters_and_components() {
        assert_eq!(
            normalize_path("/./café\\data//../\0/🦀/"),
            "./café\\data/../\0/🦀"
        );
    }
}
