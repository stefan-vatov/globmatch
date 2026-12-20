use globmatch::{
    BRACE_EXPANSION_LIMIT, CompileError, Gitignore, GitignoreError, Glob, GlobSet, IgnoreAction,
    MatchOptions, PathKind,
};

#[test]
fn expands_nested_and_adjacent_brace_groups() -> Result<(), CompileError> {
    let glob = Glob::compile(r"{src,{lib,tests}}/{main,util{,_test}}.{rs,toml}")?;
    for root in ["src", "lib", "tests"] {
        for name in ["main", "util", "util_test"] {
            for extension in ["rs", "toml"] {
                assert!(glob.is_match(&format!("{root}/{name}.{extension}")));
            }
        }
    }
    assert!(!glob.is_match("tests/util.rs.bak"));
    assert!(!glob.is_match("src/util_bench.rs"));

    let literals = Glob::compile(r"\{literal\}/{[{},],{one},two\,three}")?;
    for path in [
        "{literal}/,",
        "{literal}/}",
        "{literal}/{one}",
        "{literal}/two,three",
    ] {
        assert!(literals.is_match(path), "{path}");
    }
    assert!(!literals.is_match("{literal}/one"));
    assert!(Glob::compile("a{/,**/}b")?.is_match("a123/b"));
    assert!(Glob::compile("{src/**,docs}/index")?.is_match("src/inner/index"));
    Ok(())
}

#[test]
fn bounds_alternative_counts_at_the_documented_limit() -> Result<(), CompileError> {
    let binary = "{a,b}".repeat(10);
    assert_eq!(BRACE_EXPANSION_LIMIT, 1024);
    let at_limit = Glob::compile(&binary)?;
    assert!(at_limit.is_match("aaaaaaaaaa"));
    assert!(at_limit.is_match("bbbbbbbbbb"));
    assert!(!at_limit.is_match("aaaaaaaaabx"));

    let cases = [
        (format!("{binary}{{a,b}}"), 50),
        (format!("é{{{binary},extra}}"), 2),
        (format!("é{{{}}}", "a,".repeat(BRACE_EXPANSION_LIMIT)), 2),
    ];
    for (pattern, offset) in cases {
        assert_eq!(
            Glob::compile(&pattern).err(),
            Some(CompileError::ExpansionLimitExceeded {
                offset,
                limit: BRACE_EXPANSION_LIMIT,
            }),
        );
    }
    Ok(())
}

#[test]
fn rejects_excessive_expansions_without_recursing() {
    let nesting = 10_000;
    let pattern = format!("{}x{}", "{x,".repeat(nesting), "}".repeat(nesting));
    assert!(matches!(
        Glob::compile(&pattern),
        Err(CompileError::ExpansionLimitExceeded { .. })
    ));
}

#[test]
fn matches_scalar_boundaries_inside_deep_brace_groups() -> Result<(), CompileError> {
    let opening = "{".repeat(2048);
    let closing = "}".repeat(2048);
    let glob = Glob::compile(&format!("{opening}{{[\0-\u{10ffff}],empty}}{closing}"))?;

    for branch in ["\0", "\u{10ffff}", "empty"] {
        assert!(glob.is_match(&format!("{opening}{branch}{closing}")));
    }
    assert!(!glob.is_match(&format!("{opening}ab{closing}")));
    Ok(())
}

#[test]
fn matches_sets_with_plain_and_expanded_patterns() -> Result<(), CompileError> {
    let set = GlobSet::compile(["README.md", "src/**/mod.{rs,{json,toml}}", "x?.txt"])?;
    for path in [
        "README.md",
        "///src//mod.rs/",
        "src/nested/mod.toml",
        "x🦀.txt",
    ] {
        assert!(set.is_match(path), "{path}");
    }
    for path in [
        "docs/README.md",
        "src/mod.yaml",
        "x.txt",
        "src/.hidden/mod.rs.bak",
    ] {
        assert!(!set.is_match(path), "{path}");
    }
    let options = MatchOptions {
        ascii_case_insensitive: true,
        match_leading_dot: false,
    };
    assert!(set.is_match_with_options("readme.MD", options));
    assert!(!set.is_match_with_options("src/.hidden/mod.rs", options));
    assert!(set.is_match("src/.hidden/mod.rs"));
    assert!(!GlobSet::compile([] as [&str; 0])?.is_match(""));
    Ok(())
}

#[test]
fn singleton_set_and_glob_agree_on_normalized_paths_and_options() -> Result<(), CompileError> {
    let pattern = "{Src/**/,[a-c]/}*.{rs,TOML}";
    let glob = Glob::compile(pattern)?;
    let set = GlobSet::compile([pattern])?;
    let options = MatchOptions {
        ascii_case_insensitive: true,
        match_leading_dot: false,
    };
    let cases = [
        ("///Src//file.rs/", true, true),
        ("/src//🦀.RS/", false, true),
        ("Src/.private/file.rs", true, false),
        ("C/file.toml", false, true),
        ("c/.file.TOML", true, false),
        ("///", false, false),
    ];
    for (path, default_match, configured_match) in cases {
        assert_eq!(glob.is_match(path), default_match, "{path}");
        assert_eq!(set.is_match(path), default_match, "{path}");
        assert_eq!(
            glob.is_match_with_options(path, options),
            configured_match,
            "{path}"
        );
        assert_eq!(
            set.is_match_with_options(path, options),
            configured_match,
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn compiled_values_can_be_read_on_multiple_threads() -> Result<(), Box<dyn std::error::Error>> {
    let glob = Glob::compile("src/**/*.rs")?;
    let set = GlobSet::compile(["src/**/*.rs", "tests/**/*.rs"])?;
    let ignore = Gitignore::compile("rules", "*.rs\n!main.rs\n")?;

    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let path = "src/nested/lib.rs";
            (
                glob.is_match(path),
                set.is_match(path),
                ignore.is_ignored(path, PathKind::File),
            )
        });
        let path = "tests/main.rs";
        assert!(!glob.is_match(path));
        assert!(set.is_match(path));
        assert!(!ignore.is_ignored(path, PathKind::File));
        assert_eq!(worker.join().ok(), Some((true, true, true)));
    });
    Ok(())
}

#[test]
fn handles_ignore_escaping_and_rule_scope() -> Result<(), GitignoreError> {
    let rules = concat!(
        "# comment\r\n",
        "\r\n",
        "\\#literal\r\n",
        "\\!literal\n",
        "plain   \n",
        "space\\   \n",
        "backslash\\\\   \n",
        "/rooted\n",
        "relative/name\n",
        "cache/\n",
        "contents/**\n",
        "build{a,b}\n",
        "*.log\n",
    );
    let ignore = Gitignore::compile(".gitignore", rules)?;
    use PathKind::{Directory, File};
    let cases = [
        ("# comment", File, false),
        ("x/#literal", File, true),
        ("!literal", File, true),
        ("plain", File, true),
        ("plain ", File, false),
        ("space ", File, true),
        ("space  ", File, false),
        ("space", File, false),
        ("backslash\\", File, true),
        ("backslash\\ ", File, false),
        ("//rooted//", File, true),
        ("x/rooted", File, false),
        ("relative/name", File, true),
        ("x/relative/name", File, false),
        ("x/cache", File, false),
        ("x/cache", Directory, true),
        ("x/cache/file", File, true),
        ("contents", Directory, false),
        ("contents/item", File, true),
        ("builda", File, false),
        ("build{a,b}", File, true),
        ("x/.log", File, true),
        ("", Directory, false),
    ];
    for (path, kind, ignored) in cases {
        assert_eq!(
            ignore.is_ignored(path, kind),
            ignored,
            "{path:?} ({kind:?})"
        );
    }
    assert_eq!(
        ignore
            .matched("space ", File)
            .map(|rule| (rule.line_number, rule.rule)),
        Some((6, "space\\   "))
    );
    Ok(())
}

#[test]
fn gitignore_question_marks_consume_one_utf8_byte() -> Result<(), GitignoreError> {
    let cases = [
        ("?.log", "a.log", true),
        ("?.log", "é.log", false),
        ("??.log", "é.log", true),
        ("???.log", "é.log", false),
        ("??.log", "€.log", false),
        ("???.log", "€.log", true),
        ("????.log", "🦀.log", true),
        ("?*.log", "é.log", true),
        ("*?.log", "é.log", true),
        ("é??.log", "éé.log", true),
        ("[a-z]??.log", "aé.log", true),
        ("logs/??.log", "logs/a/b.log", false),
        (r"\?.log", "?.log", true),
        (r"\?.log", "é.log", false),
    ];

    for (rule, path, expected) in cases {
        let ignore = Gitignore::compile(".gitignore", rule)?;
        assert_eq!(
            ignore.is_ignored(path, PathKind::File),
            expected,
            "{rule:?} on {path:?}"
        );
    }
    Ok(())
}

#[test]
fn gitignore_skips_one_bom_at_the_start_of_each_file() -> Result<(), GitignoreError> {
    use PathKind::File;

    let mut ignore = Gitignore::compile(".gitignore", "\u{feff}*.log\n\u{feff}literal\n")?;
    assert!(ignore.is_ignored("app.log", File));
    assert_eq!(
        ignore
            .matched("app.log", File)
            .map(|rule| (rule.line_number, rule.rule)),
        Some((1, "\u{feff}*.log"))
    );
    assert!(ignore.is_ignored("\u{feff}literal", File));
    assert!(!ignore.is_ignored("literal", File));

    ignore.add_file("sub/.gitignore", "sub", "\u{feff}# [\r\n!app.log\r\n")?;
    assert_eq!(
        ignore
            .matched("sub/app.log", File)
            .map(|rule| (rule.line_number, rule.action)),
        Some((2, IgnoreAction::Include))
    );

    let ignore = Gitignore::compile(".gitignore", "\u{feff}\u{feff}literal")?;
    assert!(ignore.is_ignored("\u{feff}literal", File));
    assert!(!ignore.is_ignored("literal", File));
    Ok(())
}

#[test]
fn gitignore_preserves_literal_separators_in_rules() -> Result<(), GitignoreError> {
    let contents = concat!(
        "assets\\/\n",
        "docs//draft.md\n",
        "cache//\n",
        "output\\\\/\n",
        "src\\/lib.rs\n",
    );
    let ignore = Gitignore::compile(".gitignore", contents)?;
    use PathKind::{Directory, File};

    for (path, kind, rule) in [
        ("assets", File, None),
        ("assets/", Directory, None),
        ("assets/file.txt", File, None),
        ("docs/draft.md", File, None),
        ("docs//draft.md", File, None),
        ("cache//", Directory, None),
        (r"output\", File, None),
        (r"nested/output\/", Directory, Some(r"output\\/")),
        ("//src//lib.rs", File, Some(r"src\/lib.rs")),
        ("nested/src/lib.rs", File, None),
    ] {
        assert_eq!(
            ignore.matched(path, kind).map(|winning| winning.rule),
            rule,
            "{path:?} ({kind:?})"
        );
    }
    Ok(())
}

#[test]
fn reports_the_winning_rule_and_prevents_reinclusion_below_ignored_parents()
-> Result<(), GitignoreError> {
    let mut ignore = Gitignore::compile(
        ".gitignore",
        "*.log\n!keep.log\n/ignored/\n!/ignored/keep.log\n/reopen/\n!/reopen/\n",
    )?;
    ignore.add_file(
        "sub/.gitignore",
        "/sub/",
        "# nested\nkeep.log\n!local.log\n",
    )?;
    ignore.add_file("ignored/.gitignore", "ignored", "!*\n")?;

    let winner = |path| {
        ignore.matched(path, PathKind::File).map(|rule| {
            (
                rule.source,
                rule.base,
                rule.line_number,
                rule.rule,
                rule.action,
            )
        })
    };
    assert_eq!(
        winner("ignored/keep.log"),
        Some((".gitignore", "", 3, "/ignored/", IgnoreAction::Ignore))
    );
    assert_eq!(
        winner("keep.log"),
        Some((".gitignore", "", 2, "!keep.log", IgnoreAction::Include))
    );
    assert_eq!(winner("reopen/keep.log"), winner("keep.log"));
    assert_eq!(
        winner("sub/keep.log"),
        Some(("sub/.gitignore", "sub", 2, "keep.log", IgnoreAction::Ignore))
    );
    assert_eq!(
        winner("sub/nested/local.log"),
        Some((
            "sub/.gitignore",
            "sub",
            3,
            "!local.log",
            IgnoreAction::Include
        ))
    );
    assert_eq!(winner("subset/keep.log"), winner("keep.log"));
    assert_eq!(winner("reopen/file"), None);
    Ok(())
}

#[test]
fn public_entry_points_report_errors_at_original_offsets() -> Result<(), GitignoreError> {
    assert_eq!(
        Glob::compile("é/{ok,[z-a]}").err(),
        Some(CompileError::ReversedRange { offset: 9 })
    );
    assert_eq!(
        Glob::compile("é/{ok,oops").err(),
        Some(CompileError::UnclosedBrace { offset: 3 })
    );
    assert_eq!(
        Glob::compile("é/}").err(),
        Some(CompileError::UnexpectedClosingBrace { offset: 3 })
    );
    assert_eq!(
        GlobSet::compile(["good", "é/\\", "["]).err(),
        Some(CompileError::InvalidEscape { offset: 3 }),
    );

    let invalid = "# comment\n!/é/[z-a]\n";
    let err = Gitignore::compile(".gitignore", invalid).err();
    assert_eq!(
        err.as_ref()
            .map(|err| (err.source.as_str(), err.line_number, err.error)),
        Some((".gitignore", 2, CompileError::ReversedRange { offset: 7 }))
    );

    let diagnostic = err.map(|err| err.error.to_string());
    assert_eq!(diagnostic.as_deref(), Some("reversed range at byte 7"));

    let err = Gitignore::compile(".gitignore", "\u{feff}!/é/[z-a]\n").err();
    assert_eq!(
        err.as_ref()
            .map(|err| (err.source.as_str(), err.line_number, err.error)),
        Some((".gitignore", 1, CompileError::ReversedRange { offset: 10 }))
    );
    Ok(())
}

#[test]
fn failed_ignore_append_preserves_precedence_and_can_be_retried() -> Result<(), GitignoreError> {
    let mut ignore = Gitignore::compile("root", "*.tmp\n")?;
    ignore.add_file("previous", "scope", "!*.tmp\n")?;

    let contents = "keep.tmp\nextra\n";
    let error = ignore
        .add_file("updated", "//scope/", &format!("{contents}é/[\n"))
        .err();
    assert_eq!(
        error
            .as_ref()
            .map(|error| (error.source.as_str(), error.line_number, error.error)),
        Some(("updated", 3, CompileError::UnclosedBracket { offset: 3 }))
    );
    assert_eq!(
        ignore
            .matched("scope/keep.tmp", PathKind::File)
            .map(|rule| (rule.source, rule.action)),
        Some(("previous", IgnoreAction::Include))
    );
    assert_eq!(ignore.matched("scope/extra", PathKind::File), None);

    ignore.add_file("updated", "//scope/", contents)?;
    assert_eq!(
        ignore
            .matched("scope/keep.tmp", PathKind::File)
            .map(|rule| (rule.source, rule.base, rule.line_number, rule.action)),
        Some(("updated", "scope", 1, IgnoreAction::Ignore))
    );
    assert!(ignore.is_ignored("scope/extra", PathKind::File));
    Ok(())
}
