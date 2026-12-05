//! `config/default.toml`, then `config/<APP_ENV>.toml` over it, with `env(...)` values read
//! from Laravel's environment ([`Env`]: the process, then `.env`).
//!
//! Laravel for Rust 0.1.2 reads configuration from env vars into sections; it has no config
//! files to layer and no `env(...)` in them. intf's files predate the move and existing
//! installs keep theirs, so this module reads them, the way the toolkit's `configured` did:
//!
//! - Later files override earlier ones key by key (tables merge, anything else is replaced).
//! - A string `env(NAME)`, `env(NAME, default)`, `required_env(NAME)`, `secret_env(...)` or
//!   `required_secret_env(NAME)` is replaced by the variable's value. Unset (or empty) and no
//!   default: the key is left out, so the field's default applies; for `required_` forms it
//!   is an error. A malformed form is an error, never a literal.
//! - Values read through `secret_` forms, keys named like a secret (`*_key`, `*_secret`,
//!   `*_password`, `*_token`) and passwords in URLs never print: [`Listing`] shows them as
//!   `<redacted>`, and they are scrubbed from error messages.
//! - A string where a number or a bool is wanted is parsed, so `env(...)` works there too.

use std::{collections::BTreeSet, fmt, path::Path};

use laravel::config::Env;
use secrecy::{ExposeSecret, SecretString};
use serde::de::{
    self, DeserializeOwned, IntoDeserializer, Visitor,
    value::{MapAccessDeserializer, MapDeserializer, SeqDeserializer},
};
use toml::{Table, Value};

const MASK: &str = "<redacted>";

/// A loaded config: the typed value, plus what was loaded, for `config:show`.
pub struct Loaded<T> {
    /// The config.
    pub value: T,
    /// Every key set in a file or by an env var.
    pub listing: Listing,
}

/// Why the config files could not be loaded. Never holds a secret value.
#[derive(Debug)]
pub enum LoadError {
    /// `.env` exists but does not parse.
    DotEnv(String),
    /// `APP_ENV` is not a plain name, or a config file is missing, unreadable or not TOML.
    Files(String),
    /// Every `env(...)` problem at once: unset required vars and bad syntax, each with the
    /// config key it belongs to.
    Env(Vec<String>),
    /// The resolved config does not fit the struct.
    Shape(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DotEnv(e) => write!(f, "config: .env: {e}"),
            Self::Files(e) | Self::Shape(e) => write!(f, "config: {e}"),
            Self::Env(problems) => {
                write!(f, "config: {} env problem(s)", problems.len())?;
                problems.iter().try_for_each(|p| write!(f, "\n  {p}"))
            }
        }
    }
}

impl std::error::Error for LoadError {}

/// Every key set in a file or by an env var, as loaded (keys left out keep their defaults
/// and aren't listed). Secrets are held as [`SecretString`] and only ever shown redacted.
pub struct Listing(Vec<Entry>);

struct Entry {
    path: String,
    shown: String,
}

impl Listing {
    /// Show `path` as `shown`: for a value set in code after loading (Laravel's env names).
    pub fn set(&mut self, path: &str, shown: String) {
        match self.0.iter_mut().find(|e| e.path == path) {
            Some(e) => e.shown = shown,
            None => {
                let at = self.0.partition_point(|e| e.path.as_str() < path);
                self.0.insert(at, Entry { path: path.to_owned(), shown });
            }
        }
    }

    /// One `key  value` line per key, sorted, secrets as `<redacted>`.
    pub fn show(&self) -> String {
        let width = self.0.iter().map(|e| e.path.len()).max().unwrap_or(0);
        self.0.iter().map(|e| format!("{:width$}  {}\n", e.path, e.shown)).collect()
    }
}

/// Load `<dir>/default.toml` and `<dir>/<APP_ENV>.toml` when `dir` has a `default.toml`,
/// else the `(name, toml)` pairs in `embedded`. Env vars come from `env`.
pub fn load<T: DeserializeOwned>(dir: &Path, embedded: &[(&str, &str)], env: &Env) -> Result<Loaded<T>, LoadError> {
    // `Env::from_process` records a `.env` it couldn't read or parse; nothing else is read yet.
    env.validate().map_err(|e| LoadError::DotEnv(e.to_string()))?;
    let lookup = |var: &str| env.get::<String>(var);
    let app_env = lookup("APP_ENV");
    if let Some(name) = &app_env {
        check_env_name(name)?;
    }
    let mut files = Vec::new();
    if dir.join("default.toml").is_file() {
        files.push(read(&dir.join("default.toml"))?);
        if let Some(name) = &app_env {
            let path = dir.join(format!("{name}.toml"));
            if path.is_file() {
                files.push(read(&path)?);
            } else if let Some(other) =
                ["yaml", "yml", "json"].iter().map(|ext| dir.join(format!("{name}.{ext}"))).find(|p| p.is_file())
            {
                return Err(LoadError::Files(format!(
                    "{}: only TOML config files are read; convert it to {name}.toml",
                    other.display()
                )));
            }
        }
    } else {
        let file = |name: &str| embedded.iter().find(|(n, _)| *n == name).map(|(n, toml)| (format!("{n}.toml"), *toml));
        let (label, toml) = file("default").ok_or_else(|| LoadError::Files("no embedded `default` config".into()))?;
        files.push((label, toml.to_owned()));
        if let Some((label, toml)) = app_env.as_deref().and_then(file) {
            files.push((label, toml.to_owned()));
        }
    }
    let mut tree = Table::new();
    for (label, text) in files {
        let table: Table = toml::from_str(&text).map_err(|e| LoadError::Files(format!("{label}: {e}")))?;
        merge(&mut tree, table);
    }
    resolve(tree, &lookup)
}

fn read(path: &Path) -> Result<(String, String), LoadError> {
    let text = std::fs::read_to_string(path).map_err(|e| LoadError::Files(format!("{}: {e}", path.display())))?;
    Ok((path.display().to_string(), text))
}

/// `APP_ENV` names a file: a plain name only.
fn check_env_name(env: &str) -> Result<(), LoadError> {
    if env.is_empty() || !env.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') || env == "default" {
        return Err(LoadError::Files(format!(
            "APP_ENV `{env}` must be a plain name (letters, digits, `_`, `-`), not `default`"
        )));
    }
    Ok(())
}

/// `over` onto `base`: tables merge key by key, anything else replaces.
fn merge(base: &mut Table, over: Table) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(Value::Table(base)), Value::Table(over)) => merge(base, over),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

/// Resolve `env(...)` values, list what was set, deserialize.
fn resolve<T: DeserializeOwned>(tree: Table, lookup: &dyn Fn(&str) -> Option<String>) -> Result<Loaded<T>, LoadError> {
    let mut r = Resolver { lookup, secrets: BTreeSet::new(), secret_values: Vec::new(), problems: Vec::new() };
    let tree = r.table(tree, "");
    if !r.problems.is_empty() {
        r.problems.sort();
        return Err(LoadError::Env(r.problems));
    }
    let mut shown = Vec::new();
    flatten(&tree, "", &r.secrets, &mut shown);
    shown.sort_by(|a, b| a.path.cmp(&b.path));
    let value = serde_path_to_error::deserialize(Node(Value::Table(tree))).map_err(|e| {
        let mut msg = match e.path().to_string() {
            p if p == "." => e.inner().to_string(),
            p => format!("{p}: {}", e.inner()),
        };
        for s in &r.secret_values {
            msg = msg.replace(s.expose_secret(), MASK);
        }
        LoadError::Shape(msg)
    })?;
    Ok(Loaded { value, listing: Listing(shown) })
}

/// A parsed `env(...)` form.
#[derive(Debug, PartialEq)]
struct Call<'a> {
    required: bool,
    secret: bool,
    var: &'a str,
    default: Option<&'a str>,
}

/// `None`: a plain string. `Some(Err)`: starts like a form but is malformed, so a typo fails
/// instead of becoming a literal.
fn parse(s: &str) -> Option<Result<Call<'_>, String>> {
    const FORMS: [(&str, bool, bool); 4] = [
        ("required_secret_env(", true, true),
        ("required_env(", true, false),
        ("secret_env(", false, true),
        ("env(", false, false),
    ];
    let (prefix, required, secret) = FORMS.into_iter().find(|(p, ..)| s.starts_with(p))?;
    let name = &prefix[..prefix.len() - 1];
    let Some(inner) = s[prefix.len()..].strip_suffix(')') else {
        return Some(Err(format!("`{s}`: missing closing `)`")));
    };
    let (var, default) = match inner.split_once(',') {
        Some((v, d)) => (v.trim(), Some(d.trim())),
        None => (inner.trim(), None),
    };
    let valid = !var.is_empty()
        && !var.starts_with(|c: char| c.is_ascii_digit())
        && var.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !valid {
        return Some(Err(format!("`{s}`: `{var}` is not an env var name")));
    }
    if required && default.is_some() {
        return Some(Err(format!("`{s}`: {name} takes no default; use {} for one", &name["required_".len()..])));
    }
    Some(Ok(Call { required, secret, var, default }))
}

struct Resolver<'a> {
    lookup: &'a dyn Fn(&str) -> Option<String>,
    secrets: BTreeSet<String>,
    secret_values: Vec<SecretString>,
    problems: Vec<String>,
}

impl Resolver<'_> {
    fn table(&mut self, t: Table, path: &str) -> Table {
        t.into_iter()
            .filter_map(|(k, v)| {
                let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                self.value(v, &p).map(|v| (k, v))
            })
            .collect()
    }

    /// `None`: drop the key (an optional env var that is unset).
    fn value(&mut self, v: Value, path: &str) -> Option<Value> {
        match v {
            Value::Table(t) => Some(Value::Table(self.table(t, path))),
            Value::Array(a) => {
                let mut out = Vec::with_capacity(a.len());
                for item in a {
                    if let Some(item) = self.value(item, &format!("{path}[{}]", out.len())) {
                        out.push(item);
                    }
                }
                Some(Value::Array(out))
            }
            Value::String(s) => match parse(&s) {
                None => Some(Value::String(s)),
                Some(Err(e)) => {
                    self.problems.push(format!("{path}: {e}"));
                    None
                }
                Some(Ok(call)) => {
                    let Some(found) = (self.lookup)(call.var).or_else(|| call.default.map(str::to_owned)) else {
                        if call.required {
                            self.problems.push(format!("{path}: {} is not set (`{s}`)", call.var));
                        }
                        return None;
                    };
                    if call.secret {
                        self.secrets.insert(path.to_owned());
                        self.secret_values.push(SecretString::from(found.clone()));
                    }
                    Some(Value::String(found))
                }
            },
            other => Some(other),
        }
    }
}

fn flatten(t: &Table, path: &str, secrets: &BTreeSet<String>, out: &mut Vec<Entry>) {
    for (k, v) in t {
        let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
        leaf(v, &p, looks_secret(k), secrets, out);
    }
}

fn leaf(v: &Value, path: &str, named_secret: bool, secrets: &BTreeSet<String>, out: &mut Vec<Entry>) {
    let entry = |shown: String| Entry { path: path.to_owned(), shown };
    match v {
        Value::Table(t) => flatten(t, path, secrets, out),
        Value::Array(a) => {
            for (i, item) in a.iter().enumerate() {
                leaf(item, &format!("{path}[{i}]"), named_secret, secrets, out);
            }
        }
        _ if named_secret || secrets.contains(path) => out.push(entry(MASK.to_owned())),
        Value::String(s) => out.push(entry(mask_url_password(s))),
        Value::Integer(i) => out.push(entry(i.to_string())),
        Value::Float(f) => out.push(entry(f.to_string())),
        Value::Boolean(b) => out.push(entry(b.to_string())),
        Value::Datetime(d) => out.push(entry(d.to_string())),
    }
}

/// Backstop for secrets written as literals in a file.
fn looks_secret(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    ["key", "secret", "password", "token"].iter().any(|w| k.split('_').any(|part| part == *w))
}

/// `scheme://user:password@host/db` -> `scheme://user:<redacted>@host/db`.
fn mask_url_password(url: &str) -> String {
    let Some(scheme) = url.find("://") else { return url.to_owned() };
    let rest = &url[scheme + 3..];
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let Some(at) = authority.rfind('@') else { return url.to_owned() };
    match authority[..at].split_once(':') {
        Some((user, _)) => format!("{}{user}:{MASK}{}", &url[..scheme + 3], &rest[at..]),
        None => url.to_owned(),
    }
}

/// A resolved TOML value as a serde deserializer that also parses a string where a number or
/// a bool is wanted (an `env(...)` value is always a string).
struct Node(Value);

type DeError = de::value::Error;

impl<'de> IntoDeserializer<'de, DeError> for Node {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

/// `true`/`false`, also as `1`/`0`, `yes`/`no`, `on`/`off`, in any case.
fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

macro_rules! from_string {
    ($($method:ident => $visit:ident($ty:ty)),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
            match self.0 {
                Value::String(s) => match s.trim().parse::<$ty>() {
                    Ok(v) => visitor.$visit(v),
                    Err(_) => Err(de::Error::invalid_value(de::Unexpected::Str(&s), &visitor)),
                },
                other => Node(other).deserialize_any(visitor),
            }
        }
    )*};
}

impl<'de> de::Deserializer<'de> for Node {
    type Error = DeError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        match self.0 {
            Value::String(s) => visitor.visit_string(s),
            Value::Integer(i) => visitor.visit_i64(i),
            Value::Float(f) => visitor.visit_f64(f),
            Value::Boolean(b) => visitor.visit_bool(b),
            Value::Datetime(d) => visitor.visit_string(d.to_string()),
            Value::Array(a) => {
                let mut seq = SeqDeserializer::new(a.into_iter().map(Node));
                let v = visitor.visit_seq(&mut seq)?;
                seq.end()?;
                Ok(v)
            }
            Value::Table(t) => {
                let mut map = MapDeserializer::new(t.into_iter().map(|(k, v)| (k, Node(v))));
                let v = visitor.visit_map(&mut map)?;
                map.end()?;
                Ok(v)
            }
        }
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        match self.0 {
            Value::String(s) => match parse_bool(&s) {
                Some(b) => visitor.visit_bool(b),
                None => Err(de::Error::invalid_value(de::Unexpected::Str(&s), &visitor)),
            },
            other => Node(other).deserialize_any(visitor),
        }
    }

    from_string! {
        deserialize_i8 => visit_i8(i8),
        deserialize_i16 => visit_i16(i16),
        deserialize_i32 => visit_i32(i32),
        deserialize_i64 => visit_i64(i64),
        deserialize_u8 => visit_u8(u8),
        deserialize_u16 => visit_u16(u16),
        deserialize_u32 => visit_u32(u32),
        deserialize_u64 => visit_u64(u64),
        deserialize_f32 => visit_f32(f32),
        deserialize_f64 => visit_f64(f64),
    }

    /// A key that is present is `Some`; an unset `env(...)` leaves the key out.
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, DeError> {
        visitor.visit_newtype_struct(self)
    }

    /// `"variant"`, or `{ variant = ... }`.
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, DeError> {
        match self.0 {
            Value::String(s) => visitor.visit_enum(s.into_deserializer()),
            Value::Table(t) if t.len() == 1 => visitor
                .visit_enum(MapAccessDeserializer::new(MapDeserializer::new(t.into_iter().map(|(k, v)| (k, Node(v)))))),
            other => Node(other).deserialize_any(visitor),
        }
    }

    serde::forward_to_deserialize_any! {
        i128 u128 char str string bytes byte_buf unit unit_struct seq tuple tuple_struct map struct
        identifier ignored_any
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde::Deserialize;

    use super::*;

    fn lookup(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let vars: HashMap<String, String> = vars.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        move |k| vars.get(k).filter(|v| !v.is_empty()).cloned()
    }

    fn tree(files: &[&str]) -> Table {
        let mut tree = Table::new();
        for f in files {
            merge(&mut tree, toml::from_str(f).expect("toml"));
        }
        tree
    }

    #[derive(Deserialize, Debug)]
    #[serde(deny_unknown_fields)]
    struct App {
        name: String,
        #[serde(default)]
        port: Option<u16>,
        debug: bool,
        key: SecretString,
        #[serde(default)]
        hosts: Vec<String>,
        #[serde(default)]
        nested: Nested,
    }

    #[derive(Deserialize, Debug, Default)]
    #[serde(default, deny_unknown_fields)]
    struct Nested {
        token: Option<SecretString>,
        #[serde(with = "crate::config::duration")]
        every: std::time::Duration,
    }

    const BASE: &str = r#"
name = "env(APP_NAME, demo)"
port = "env(PORT)"
debug = "env(DEBUG, false)"
key = "required_secret_env(APP_KEY)"
hosts = ["a", "env(EXTRA_HOST)", "b"]
"#;

    #[test]
    fn resolves_defaults_types_and_secrets() {
        let vars = lookup(&[("APP_KEY", "s3cr3t"), ("PORT", "8080"), ("DEBUG", "true")]);
        let l = resolve::<App>(tree(&[BASE]), &vars).expect("loads");
        assert_eq!(l.value.name, "demo");
        assert_eq!(l.value.port, Some(8080));
        assert!(l.value.debug);
        assert_eq!(l.value.key.expose_secret(), "s3cr3t");
        assert_eq!(l.value.hosts, ["a", "b"], "unset optional array items are dropped");
        let shown = l.listing.show();
        assert!(!shown.contains("s3cr3t"), "{shown}");
        assert!(shown.lines().any(|line| line.starts_with("key ") && line.ends_with(MASK)), "{shown}");
    }

    #[test]
    fn later_files_override_key_by_key() {
        let over = "debug = true\nhosts = [\"c\"]\n[nested]\nevery = \"2h\"\ntoken = \"secret_env(TOKEN)\"\n";
        let l = resolve::<App>(tree(&[BASE, over]), &lookup(&[("APP_KEY", "k"), ("TOKEN", "t0k")])).expect("loads");
        assert!(l.value.debug);
        assert_eq!(l.value.name, "demo", "keys the override leaves alone stay");
        assert_eq!(l.value.hosts, ["c"], "arrays are replaced");
        assert_eq!(l.value.nested.every, std::time::Duration::from_secs(7200));
        assert!(!l.listing.show().contains("t0k"));
    }

    #[test]
    fn reports_every_missing_required_var_at_once() {
        let t = tree(&["name = \"required_env(APP_NAME)\"\ndebug = false\nkey = \"required_secret_env(APP_KEY)\"\n"]);
        let err = resolve::<App>(t, &lookup(&[("APP_NAME", "")])).err().expect("fails");
        let LoadError::Env(problems) = &err else { panic!("{err}") };
        assert_eq!(problems.len(), 2, "{err}");
        assert!(err.to_string().contains("APP_KEY is not set"), "{err}");
    }

    #[test]
    fn malformed_forms_fail_instead_of_becoming_literals() {
        for bad in ["env(APP_KEY", "required_env(APP_KEY, x)", "env(1BAD)", "secret_env()", "env(A-B)"] {
            assert!(matches!(parse(bad), Some(Err(_))), "{bad}");
        }
        for plain in ["environment", "my env(X)", "", "envy"] {
            assert!(parse(plain).is_none(), "{plain}");
        }
        assert_eq!(
            parse("env(X, a, b)"),
            Some(Ok(Call { required: false, secret: false, var: "X", default: Some("a, b") }))
        );
    }

    #[test]
    fn shape_errors_name_the_key_and_never_print_secrets() {
        #[derive(Deserialize, Debug)]
        struct Port {
            #[allow(dead_code)]
            port: u16,
        }
        let err = resolve::<Port>(tree(&["port = \"required_secret_env(PORT)\"\n"]), &lookup(&[("PORT", "hunter2")]))
            .err()
            .expect("fails");
        let msg = err.to_string();
        assert!(matches!(err, LoadError::Shape(_)), "{msg}");
        assert!(msg.contains("port") && !msg.contains("hunter2"), "{msg}");
        let unknown = resolve::<App>(tree(&[BASE, "nmae = \"typo\"\n"]), &lookup(&[("APP_KEY", "k")]));
        assert!(matches!(unknown, Err(LoadError::Shape(_))), "unknown keys fail");
    }

    #[test]
    fn url_passwords_and_named_keys_are_redacted() {
        let t = tree(&["name = \"postgres://u:pw@h/db\"\ndebug = false\nkey = \"literal-in-file\"\n"]);
        let shown = resolve::<App>(t, &lookup(&[])).expect("loads").listing.show();
        assert!(!shown.contains("pw@") && !shown.contains("literal-in-file"), "{shown}");
        assert!(shown.contains("postgres://u:<redacted>@h/db"), "{shown}");
        assert_eq!(mask_url_password("postgres://h/db?x=a@b"), "postgres://h/db?x=a@b");
        assert!(looks_secret("app_key") && looks_secret("client_secret") && !looks_secret("monkey"));
    }

    #[test]
    fn app_env_is_a_plain_name() {
        for bad in ["../etc", "default", "a/b", ""] {
            assert!(check_env_name(bad).is_err(), "{bad}");
        }
        assert!(check_env_name("production").is_ok());
    }
}
