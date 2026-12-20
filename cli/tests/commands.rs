use std::{
    error::Error,
    fs,
    io::{self, Write},
    process::{Command, Output, Stdio},
};

use globmatch::{BRACE_EXPANSION_LIMIT, CompileError, Gitignore, Glob, PathKind};
use serde_json::{Value, json};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_globmatch"))
}

fn filter(pattern: &str, input: &[u8]) -> io::Result<Output> {
    let mut child = cli()
        .args(["filter", pattern])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("expected piped stdin"))?;
    if let Err(error) = stdin.write_all(input)
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        return Err(error);
    }
    drop(stdin);
    child.wait_with_output()
}

#[test]
fn match_prints_each_matching_path_and_succeeds_when_any_match() -> io::Result<()> {
    for (paths, code, stdout) in [
        (
            &["src/main.rs", "src/nested/lib.rs"][..],
            0,
            "src/main.rs\nsrc/nested/lib.rs\n",
        ),
        (
            &[
                "README.md",
                "//src//main.rs",
                "src/styles.css",
                "src/nested/lib.rs",
            ],
            0,
            "//src//main.rs\nsrc/nested/lib.rs\n",
        ),
        (&["README.md", "src/styles.css"], 1, ""),
    ] {
        let output = cli().args(["match", "src/**/*.rs"]).args(paths).output()?;
        assert_eq!(output.status.code(), Some(code));
        assert_eq!(output.stdout, stdout.as_bytes());
        assert!(output.stderr.is_empty());
    }
    Ok(())
}

#[test]
fn match_and_filter_report_bad_patterns() -> io::Result<()> {
    let pattern = "sample-pattern/é/[";
    let error = CompileError::UnclosedBracket { offset: 18 };
    assert_eq!(Glob::compile(pattern).err(), Some(error));

    for output in [
        cli().args(["match", pattern, "sample.rs"]).output()?,
        filter(pattern, b"sample.rs\n")?,
    ] {
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(
            output.stderr,
            format!("globmatch: invalid pattern: {error}\n").into_bytes()
        );
    }
    Ok(())
}

#[test]
fn match_and_filter_agree_with_glob_on_scalar_boundaries() -> Result<(), Box<dyn Error>> {
    let pattern = "é/**/{[\u{d7ff}-\u{e000}],\u{10ffff}}.rs";
    let glob = Glob::compile(pattern)?;

    for (path, matched) in [
        ("//é//\u{d7ff}.rs/", true),
        ("é/.hidden/\u{e000}.rs", true),
        ("é/\u{10ffff}.rs", true),
        ("é/\u{e001}.rs", false),
        ("é/\u{10ffff}.RS", false),
        ("///", false),
    ] {
        assert_eq!(glob.is_match(path), matched, "{path:?}");

        let output = cli().args(["match", pattern, path]).output()?;
        assert_eq!(output.status.code(), Some(i32::from(!matched)), "{path:?}");
        let printed_path = format!("{path}\n");
        assert_eq!(
            output.stdout,
            if matched {
                printed_path.as_bytes()
            } else {
                b""
            }
        );
        assert!(output.stderr.is_empty());

        let line = format!("{path}\r\n");
        let output = filter(pattern, line.as_bytes())?;
        assert!(output.status.success(), "{path:?}");
        assert_eq!(output.stdout, if matched { line.as_bytes() } else { b"" });
        assert!(output.stderr.is_empty());
    }
    Ok(())
}

#[test]
fn match_and_filter_agree_at_brace_expansion_limit() -> Result<(), Box<dyn Error>> {
    let path = "bbbbbbbbbb";
    let line = b"bbbbbbbbbb\n";
    let at_limit = "{a,b}".repeat(10);
    assert_eq!(2_usize.pow(10), BRACE_EXPANSION_LIMIT);
    assert!(Glob::compile(&at_limit)?.is_match(path));

    let output = cli().args(["match", &at_limit, path]).output()?;
    assert!(output.status.success());
    assert_eq!(output.stdout, line);
    assert!(output.stderr.is_empty());

    let output = filter(&at_limit, line)?;
    assert!(output.status.success());
    assert_eq!(output.stdout, line);
    assert!(output.stderr.is_empty());

    let over_limit = format!("{{{at_limit},a}}");
    let error = CompileError::ExpansionLimitExceeded {
        offset: 0,
        limit: BRACE_EXPANSION_LIMIT,
    };
    assert_eq!(Glob::compile(&over_limit).err(), Some(error));
    for output in [
        cli().args(["match", &over_limit, path]).output()?,
        filter(&over_limit, line)?,
    ] {
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(
            output.stderr,
            format!("globmatch: invalid pattern: {error}\n").into_bytes()
        );
    }
    Ok(())
}

#[test]
fn filter_preserves_matching_lines_and_their_endings() -> io::Result<()> {
    let output = filter(
        "src/**/*.rs",
        b"src/lib.rs\r\nREADME.md\n\nsrc/nested/main.rs\nsrc/style.css\nsrc/end.rs",
    )?;
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        b"src/lib.rs\r\nsrc/nested/main.rs\nsrc/end.rs"
    );
    assert!(output.stderr.is_empty());
    Ok(())
}

#[test]
fn filter_reports_invalid_utf8_after_emitting_valid_lines() -> io::Result<()> {
    let output = filter("*.rs", b"first.rs\nlater\xff\n")?;
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"first.rs\n");
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("globmatch: cannot read stdin:"));
    Ok(())
}

#[test]
fn explain_reports_the_winning_rule_and_ignored_ancestors() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let source = ".gitignore";
    let contents = "# example\n*.log\n!keep.log\ncache/\n!cache/keep.log\n";
    fs::write(dir.path().join(source), contents)?;
    let rules = Gitignore::compile(source, contents)?;

    for (path, kind, winner) in [
        ("keep.log", PathKind::File, Some((source, 3, "!keep.log"))),
        (
            "//cache//",
            PathKind::Directory,
            Some((source, 4, "cache/")),
        ),
        (
            "cache/keep.log",
            PathKind::File,
            Some((source, 4, "cache/")),
        ),
        ("cache", PathKind::File, None),
    ] {
        assert_eq!(
            rules
                .matched(path, kind)
                .map(|rule| (rule.source, rule.line_number, rule.rule)),
            winner,
            "{path:?}"
        );
        let expected = match winner {
            Some((source, line, rule)) => format!("{source}:{line}: {rule}\n"),
            None => format!("No matching rule for {path:?}\n"),
        };
        let output = cli()
            .current_dir(dir.path())
            .args(["explain", "--gitignore", source, path])
            .output()?;
        assert!(output.status.success());
        assert_eq!(output.stdout, expected.into_bytes());
        assert!(output.stderr.is_empty());
    }
    Ok(())
}

#[test]
fn explain_json_reports_outcome_and_winning_rule() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let source = ".gitignore";
    let negated_rule = "!keep\"\\\\\t🦀.log";
    fs::write(
        dir.path().join(source),
        format!("*.log\n{negated_rule}\ncache/\n!cache/keep.log\n"),
    )?;

    for (path, ignored, outcome, file, line, rule, negated) in [
        (
            "error.log",
            true,
            "ignored",
            Some(source),
            Some(1),
            Some("*.log"),
            false,
        ),
        (
            "//cache//keep.log",
            true,
            "ignored",
            Some(source),
            Some(3),
            Some("cache/"),
            false,
        ),
        (
            "keep\"\\\t🦀.log",
            false,
            "unignored",
            Some(source),
            Some(2),
            Some(negated_rule),
            true,
        ),
        ("read\nme.txt", false, "no_match", None, None, None, false),
    ] {
        let output = cli()
            .current_dir(dir.path())
            .args(["explain", "--gitignore", source, path, "--json"])
            .output()?;
        assert!(output.status.success(), "{path:?}");
        assert!(output.stderr.is_empty());
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout)?,
            json!({
                "path": path,
                "ignored": ignored,
                "outcome": outcome,
                "file": file,
                "line": line,
                "rule": rule,
                "negated": negated
            })
        );
    }
    Ok(())
}

#[test]
fn explain_reports_unreadable_files_and_malformed_rules() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("malformed.ignore"), "*.rs\né/[\n")?;
    for (file, diagnostic) in [
        ("missing.ignore", "cannot read \"missing.ignore\""),
        (
            "malformed.ignore",
            "malformed.ignore:2: unclosed bracket at byte 3",
        ),
    ] {
        for json_flag in [None, Some("--json")] {
            let output = cli()
                .current_dir(dir.path())
                .args(["explain", "--gitignore", file])
                .args(json_flag)
                .arg("sample.rs")
                .output()?;
            assert_eq!(output.status.code(), Some(2));
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8_lossy(&output.stderr).contains(diagnostic));
        }
    }
    Ok(())
}
