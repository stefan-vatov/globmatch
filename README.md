# globmatch

Zero-dependency Rust library and CLI for linear-time POSIX glob matching, bounded brace expansion, and ordered `.gitignore` rule evaluation.

## Features

- **Zero core runtime dependencies** — the `globmatch` library uses only the Rust standard library.
- **Panic-free discipline** — `unwrap_used`, `expect_used`, and `panic` are denied via workspace Clippy lints.
- **Linear-time wildcard matching** — avoids catastrophic backtracking on adversarial glob patterns, with a bounded brace-expansion limit (`BRACE_EXPANSION_LIMIT = 1024`).
- **Ordered `.gitignore` evaluation** — handles comments, negation (`!`), directory-only trailing `/`, anchoring, UTF-8 BOMs, and rule-by-rule `explain` diagnostics.

## Installation

```sh
cargo install --path cli
```

## CLI Usage

```sh
# Print paths matching a glob pattern
globmatch match "src/**/*.{rs,toml}" src/lib.rs src/main.rs README.md

# Filter newline-delimited paths from stdin
printf "src/lib.rs\ntarget/debug/app\n" | globmatch filter "src/**/*.rs"

# Explain which .gitignore rule wins for a path (human or JSON)
globmatch explain --gitignore .gitignore target/debug/app
globmatch explain --gitignore .gitignore --json target/
```

## Library Usage

```rust
use globmatch::{Gitignore, Glob, PathKind};

let glob = Glob::new("src/**/*.{rs,toml}").unwrap();
assert!(glob.is_match("src/pattern/matcher.rs"));

let rules = Gitignore::parse("target/\n!target/keep.txt\n").unwrap();
let matched = rules.matched("target/keep.txt", PathKind::File);
assert!(matched.is_some());
```

## Development

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## License

MIT — see [LICENSE](LICENSE).
