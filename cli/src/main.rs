use std::{
    error::Error,
    fs,
    io::{self, BufRead, Write},
    process::ExitCode,
};

use clap::{Parser, Subcommand};
use globmatch::{Gitignore, GitignoreMatch, Glob, IgnoreAction, PathKind};
use serde::Serialize;

#[derive(Parser)]
#[command(
    name = "globmatch",
    about = "Match paths with glob or Git ignore rules"
)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print paths that match a glob pattern.
    Match {
        pattern: String,
        #[arg(required = true, value_name = "PATH")]
        paths: Vec<String>,
    },
    /// Print lines from standard input that match a glob pattern.
    Filter { pattern: String },
    /// Show the winning rule for a path relative to the ignore file's directory.
    Explain {
        #[arg(long, value_name = "FILE")]
        gitignore: String,
        /// Print the explanation as JSON.
        #[arg(long)]
        json: bool,
        /// Append a slash to identify a directory.
        path: String,
    },
}

fn main() -> ExitCode {
    let args = match Args::try_parse() {
        Ok(args) => args,
        Err(error) => {
            let code = if error.use_stderr() { 2 } else { 0 };
            return match error.print() {
                Ok(()) => ExitCode::from(code),
                Err(_) => ExitCode::from(2),
            };
        }
    };

    match run(args.command) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "globmatch: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(command: Command) -> Result<ExitCode, Box<dyn Error>> {
    match command {
        Command::Match { pattern, paths } => match_paths(&pattern, &paths),
        Command::Filter { pattern } => {
            filter(&pattern)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Explain {
            gitignore,
            json,
            path,
        } => {
            explain(&gitignore, &path, json)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn match_paths(pattern: &str, paths: &[String]) -> Result<ExitCode, Box<dyn Error>> {
    let glob = Glob::compile(pattern).map_err(|error| format!("invalid pattern: {error}"))?;
    let mut output = io::stdout().lock();
    let mut status = ExitCode::from(1);

    for path in paths.iter().filter(|path| glob.is_match(path)) {
        writeln!(output, "{path}").map_err(|error| format!("cannot write stdout: {error}"))?;
        status = ExitCode::SUCCESS;
    }
    output
        .flush()
        .map_err(|error| format!("cannot write stdout: {error}"))?;
    Ok(status)
}

fn filter(pattern: &str) -> Result<(), Box<dyn Error>> {
    let glob = Glob::compile(pattern).map_err(|error| format!("invalid pattern: {error}"))?;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut line = String::new();

    loop {
        line.clear();
        let bytes = input
            .read_line(&mut line)
            .map_err(|error| format!("cannot read stdin: {error}"))?;
        if bytes == 0 {
            break;
        }

        let path = match line.strip_suffix('\n') {
            Some(path) => path.strip_suffix('\r').unwrap_or(path),
            None => &line,
        };
        if glob.is_match(path) {
            output
                .write_all(line.as_bytes())
                .map_err(|error| format!("cannot write stdout: {error}"))?;
        }
    }

    output
        .flush()
        .map_err(|error| format!("cannot write stdout: {error}").into())
}

fn explain(file: &str, path: &str, json: bool) -> Result<(), Box<dyn Error>> {
    let contents =
        fs::read_to_string(file).map_err(|error| format!("cannot read {file:?}: {error}"))?;
    let rules = Gitignore::compile(file, &contents)?;
    let kind = if path.ends_with('/') {
        PathKind::Directory
    } else {
        PathKind::File
    };
    let winning = rules.matched(path, kind);
    let mut output = io::stdout().lock();
    let result = if json {
        write_json_explanation(&mut output, winning, path)
    } else {
        write_human_explanation(&mut output, winning, path)
    };
    result
        .and_then(|()| output.flush())
        .map_err(|error| format!("cannot write stdout: {error}").into())
}

#[derive(Serialize)]
struct JsonExplanation<'a> {
    path: &'a str,
    ignored: bool,
    outcome: &'static str,
    file: Option<&'a str>,
    line: Option<usize>,
    rule: Option<&'a str>,
    negated: bool,
}

fn write_json_explanation(
    output: &mut impl Write,
    winning: Option<GitignoreMatch<'_>>,
    path: &str,
) -> io::Result<()> {
    let (ignored, outcome, negated) = match winning.map(|rule| rule.action) {
        Some(IgnoreAction::Ignore) => (true, "ignored", false),
        Some(IgnoreAction::Include) => (false, "unignored", true),
        None => (false, "no_match", false),
    };
    let explanation = JsonExplanation {
        path,
        ignored,
        outcome,
        file: winning.map(|rule| rule.source),
        line: winning.map(|rule| rule.line_number),
        rule: winning.map(|rule| rule.rule),
        negated,
    };
    serde_json::to_writer(&mut *output, &explanation)?;
    writeln!(output)
}

fn write_human_explanation(
    output: &mut impl Write,
    winning: Option<GitignoreMatch<'_>>,
    path: &str,
) -> io::Result<()> {
    match winning {
        Some(rule) => writeln!(
            output,
            "{}:{}: {}",
            rule.source, rule.line_number, rule.rule
        ),
        None => writeln!(output, "No matching rule for {path:?}"),
    }
}
