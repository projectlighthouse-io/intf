//! SQL style: every keyword and function in our SQL is uppercase, identifiers lowercase.
//! Scans the migrations and the SQL string literals in every crate, and reports each
//! lowercase keyword as `file:line`. No dependencies: a small tokenizer over the text.

use std::path::{Path, PathBuf};

/// Words that must be uppercase wherever they appear as SQL (outside comments and quotes).
const KEYWORDS: &[&str] = &[
    "select",
    "from",
    "where",
    "and",
    "or",
    "not",
    "null",
    "is",
    "in",
    "insert",
    "into",
    "values",
    "update",
    "set",
    "delete",
    "join",
    "left",
    "inner",
    "outer",
    "cross",
    "on",
    "as",
    "order",
    "by",
    "group",
    "having",
    "limit",
    "offset",
    "returning",
    "distinct",
    "case",
    "when",
    "then",
    "else",
    "end",
    "exists",
    "between",
    "like",
    "glob",
    "escape",
    "asc",
    "desc",
    "union",
    "all",
    "conflict",
    "do",
    "nothing",
    "ignore",
    "replace",
    "begin",
    "immediate",
    "commit",
    "rollback",
    "create",
    "table",
    "index",
    "unique",
    "primary",
    "foreign",
    "references",
    "default",
    "check",
    "constraint",
    "alter",
    "add",
    "column",
    "drop",
    "if",
    "strict",
    "without",
    "autoincrement",
    "collate",
    "nocase",
    "restrict",
    "cascade",
    "integer",
    "text",
    "blob",
    "real",
    "bigint",
    "current_timestamp",
    // Postgres types and words (`uuid` is also a column name here, so it isn't listed).
    "bigserial",
    "bytea",
    "jsonb",
    "timestamptz",
    "citext",
    "boolean",
    "double",
    "precision",
    "extension",
];

/// Functions: uppercase when called.
const FUNCTIONS: &[&str] = &[
    "count",
    "coalesce",
    "max",
    "min",
    "sum",
    "avg",
    "length",
    "json_valid",
    "json_type",
    "json_extract",
    "lower",
    "upper",
    "ifnull",
    "strftime",
    "abs",
    "round",
    "substr",
    "trim",
    "jsonb_typeof",
    "now",
];

/// Keywords that are also column names here (`instance_settings.key`): only checked right
/// after the word that makes them a keyword.
const AFTER: &[(&str, &str)] = &[("key", "primary"), ("key", "foreign"), ("rowid", "without")];

/// Statements a Rust string literal must start with to count as SQL.
const STATEMENTS: &[&str] = &["select", "insert", "update", "delete", "with", "create", "alter", "begin"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && path.file_name().is_some_and(|n| n != "target") {
            files(&path, ext, out);
        } else if path.extension().is_some_and(|e| e == ext) {
            out.push(path);
        }
    }
}

/// Lowercase keywords in `sql`, as offsets into it.
fn lowercase_keywords(sql: &str) -> Vec<(usize, String)> {
    let bytes = sql.as_bytes();
    let (mut found, mut i, mut prev) = (Vec::new(), 0, String::new());
    while i < bytes.len() {
        let c = bytes[i];
        if sql[i..].starts_with("--") {
            i = sql[i..].find('\n').map_or(bytes.len(), |n| i + n);
        } else if c == b'\'' || c == b'"' {
            i = sql[i + 1..].find(c as char).map_or(bytes.len(), |n| i + n + 2);
        } else if c == b'{' {
            // A format!() placeholder like {MACHINE}.
            i = sql[i..].find('}').map_or(bytes.len(), |n| i + n + 1);
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &sql[start..i];
            let member = start > 0 && bytes[start - 1] == b'.';
            let called = sql[i..].trim_start().starts_with('(');
            let lower = word.to_ascii_lowercase();
            let is_keyword = match AFTER.iter().filter(|(w, _)| *w == lower).map(|(_, p)| *p).collect::<Vec<_>>() {
                after if !after.is_empty() => after.contains(&prev.as_str()),
                _ => KEYWORDS.contains(&lower.as_str()) || (called && FUNCTIONS.contains(&lower.as_str())),
            };
            if is_keyword && !member && word != word.to_ascii_uppercase() {
                found.push((start, word.to_owned()));
            }
            prev = lower;
        } else {
            i += 1;
        }
    }
    found
}

/// The SQL string literals in Rust source: `(offset of the body, body)`.
fn rust_sql(src: &str) -> Vec<(usize, String)> {
    let bytes = src.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < bytes.len() {
        match bytes[i] {
            b'/' if src[i..].starts_with("//") => i = src[i..].find('\n').map_or(bytes.len(), |n| i + n),
            b'\'' => {
                // A char literal ('"', '\\'); lifetimes ('a) have no closing quote nearby.
                let close = src[i + 1..].char_indices().take(4).find(|(_, c)| *c == '\'').map(|(n, _)| n);
                i += close.map_or(1, |n| n + 2);
            }
            b'"' => {
                let start = i + 1;
                let mut j = start;
                while j < bytes.len() && bytes[j] != b'"' {
                    j += if bytes[j] == b'\\' { 2 } else { 1 };
                }
                let body = &src[start..j.min(bytes.len())];
                let first = body.split_whitespace().next().unwrap_or_default();
                if STATEMENTS.contains(&first.to_ascii_lowercase().as_str())
                    && (first == first.to_ascii_lowercase() || first == first.to_ascii_uppercase())
                {
                    out.push((start, body.to_owned()));
                }
                i = j + 1;
            }
            _ => i += 1,
        }
    }
    out
}

/// Where `sql` uses a `?` placeholder, outside quotes.
fn placeholder(sql: &str) -> Option<usize> {
    let mut quoted = false;
    sql.char_indices().find_map(|(i, c)| {
        if c == '\'' {
            quoted = !quoted;
        }
        (c == '?' && !quoted).then_some(i)
    })
}

fn line_of(src: &str, offset: usize) -> usize {
    src[..offset].matches('\n').count() + 1
}

#[test]
fn sql_keywords_are_uppercase() {
    let root = root();
    let mut problems = Vec::new();
    let mut sql_files = Vec::new();
    files(&root.join("migrations"), "sql", &mut sql_files);
    files(&root.join("migrations-pg"), "sql", &mut sql_files);
    for path in sql_files {
        let src = std::fs::read_to_string(&path).expect("read");
        for (at, word) in lowercase_keywords(&src) {
            problems.push(format!("{}:{}: {word}", path.display(), line_of(&src, at)));
        }
    }
    let mut rust_files = Vec::new();
    files(&root.join("crates"), "rs", &mut rust_files);
    // This file holds the keyword lists and lowercase examples on purpose.
    for path in rust_files.into_iter().filter(|p| !p.ends_with("store/tests/sql_style.rs")) {
        let src = std::fs::read_to_string(&path).expect("read");
        for (start, body) in rust_sql(&src) {
            for (at, word) in lowercase_keywords(&body) {
                problems.push(format!("{}:{}: {word}", path.display(), line_of(&src, start + at)));
            }
            // `$1, $2, …`: the same text runs on SQLite and Postgres; `?` is SQLite only.
            if let Some(at) = placeholder(&body) {
                problems.push(format!("{}:{}: `?` placeholder (use $N)", path.display(), line_of(&src, start + at)));
            }
        }
    }
    assert!(problems.is_empty(), "lowercase SQL keywords:\n{}", problems.join("\n"));
}

#[test]
fn the_checker_catches_and_spares() {
    let words = |s: &str| lowercase_keywords(s).into_iter().map(|(_, w)| w).collect::<Vec<_>>();
    assert_eq!(words("SELECT id from users where id > 20"), ["from", "where"]);
    assert_eq!(words("SELECT COUNT(*) FROM t -- order by in a comment"), Vec::<String>::new());
    assert_eq!(words("SELECT 'and or' FROM t WHERE excluded.set = 1"), Vec::<String>::new(), "quotes, members");
    assert_eq!(words("CREATE TABLE s (key TEXT PRIMARY key)"), ["key"], "the column `key` is fine");
    assert_eq!(words("SELECT count(*), max FROM t"), ["count"], "a column called max isn't a call");
    assert_eq!(rust_sql(r#"query("select 1") ; msg("Delete the file")"#).len(), 1);
    assert_eq!(placeholder("SELECT x FROM t WHERE id = ?"), Some(27));
    assert_eq!(placeholder("SELECT '?' FROM t WHERE id = $1"), None);
}

/// Files still allowed raw `sqlx::query*` calls, and how many: everything else runs on Laravel
/// models. Each entry's reason is in `crates/store/RAW_SQL.md`. Lower a count when a query moves
/// to a model; never raise one without a RAW_SQL.md entry.
const RAW_SQL: &[(&str, usize)] = &[
    // Not table groups of a wave: identity's tables, Laravel's sessions, and tooling.
    ("crates/identity/src/passkeys.rs", 7),
    ("crates/identity/src/teams.rs", 10),
    ("crates/identity/src/two_factor.rs", 16),
    ("crates/server/src/backup.rs", 2),
    ("crates/server/src/commands/mod.rs", 1),
    ("crates/server/src/database.rs", 3),
    ("crates/server/src/legacy_sign_in.rs", 2),
    ("crates/server/src/reencrypt.rs", 4),
    ("crates/server/src/session_store.rs", 10),
    ("crates/server/src/sessions.rs", 3),
    ("crates/store/src/lib.rs", 1),
    ("crates/store/src/teams.rs", 4),
    // One-statement atomic writes a model can't express (RAW_SQL.md table).
    ("crates/server/src/social.rs", 1),
    ("crates/server/src/users.rs", 1),
    ("crates/store/src/access.rs", 1),
    ("crates/store/src/alerts.rs", 1),
    // Waves 5, 6, 10: set when they merge.
    ("crates/store/src/connections.rs", 4),
    ("crates/store/src/logs.rs", 8),
    ("crates/store/src/machines.rs", 27),
    ("crates/store/src/mesh.rs", 18),
];

#[test]
fn raw_sql_only_where_allowed() {
    let root = root();
    let mut rs = Vec::new();
    for krate in ["identity", "server", "store"] {
        files(&root.join("crates").join(krate).join("src"), "rs", &mut rs);
    }
    let mut problems = Vec::new();
    for path in rs {
        let rel = path.strip_prefix(&root).expect("under root").to_string_lossy().replace('\\', "/");
        let used = std::fs::read_to_string(&path).expect("read").matches("sqlx::query").count();
        let allowed = RAW_SQL.iter().find(|(f, _)| *f == rel).map_or(0, |(_, n)| *n);
        if used > allowed {
            problems.push(format!("{rel}: {used} raw sqlx::query calls, {allowed} allowed"));
        }
    }
    assert!(
        problems.is_empty(),
        "raw SQL outside the allowlist (see crates/store/RAW_SQL.md):\n{}",
        problems.join("\n")
    );
}
