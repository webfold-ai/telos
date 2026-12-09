//! The read floor: the "no secret is ever read or printed" rule, made mechanical for every tool.
//!
//! `auth::floor_trip` covers Edit/Write only. This module is the same rank-0 rule for the
//! tools that *read*: `Read`, `Grep`, and above all `Bash` (and the Pi spellings `read`, `grep`,
//! `bash`). It is policy, so it lives here in Rust; `telos-hook gate` and `telos-hook harness check`
//! are thin bindings over [`check`].
//!
//! What it is: a pre-exec *operand* gate. It tokenises the command the way a shell would (quotes,
//! `\cat`, `$'..'`, `$(..)`, backticks, `<(..)`, heredocs, redirections, `cd`, `VAR=value`,
//! `for x in ..`, `bash -c`, `eval`, `xargs`, `find -exec`, globs, braces, `~`/`$HOME`), resolves
//! every operand to candidate paths (lexically and through symlinks) and refuses when an operand
//! of anything but an existence/listing command is a secret path, or when a content reader is
//! handed an operand it cannot resolve. It fails closed: a command it cannot parse is refused.
//!
//! What it is not: it cannot see inside a script file, a string an interpreter builds at run time,
//! git history, or a tool that is not routed through the hook. Those are the documented residuals.
//!
//! Refusals name the path or variable *name*, never any content.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use crate::session_io;

/// Which floor a refusal came from. Both are rank 0: neither is ever authorised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Floor {
    /// A secret would have been read or printed.
    Secrets,
    /// A session transcript would have been read, watched or walked from the filesystem.
    SessionTranscript,
    /// A harness's own scattered memory location would have been written to or read from.
    MemoryScatter,
}

/// A refusal: the rule that tripped and a content-free explanation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub rule: &'static str,
    pub detail: String,
    /// The floor that refused. Both floors refuse unconditionally.
    pub floor: Floor,
}

impl Refusal {
    fn new(rule: &'static str, detail: impl Into<String>) -> Self {
        Self {
            rule,
            detail: detail.into(),
            floor: Floor::Secrets,
        }
    }
    fn session_transcript(rule: &'static str, detail: impl Into<String>) -> Self {
        Self {
            rule,
            detail: detail.into(),
            floor: Floor::SessionTranscript,
        }
    }
    fn memory_scatter(rule: &'static str, detail: impl Into<String>) -> Self {
        Self {
            rule,
            detail: detail.into(),
            floor: Floor::MemoryScatter,
        }
    }
    pub fn message(&self) -> String {
        match self.floor {
            Floor::Secrets => format!(
                "[secrets-floor] blocked ({}): {} Rank 0: reading or printing a secret is never authorised; no harness changes that.",
                self.rule, self.detail
            ),
            Floor::SessionTranscript => format!(
                "[session-io-floor] blocked ({}): {} Rank 0: an agent never reads, watches or walks a session transcript from the filesystem; the route named above is the only way in, and no harness changes that.",
                self.rule, self.detail
            ),
            Floor::MemoryScatter => format!(
                "[memory-floor] blocked ({}): {} Rank 0: a harness's memory lives in our store, not in its own scattered directory; the route named above is the only way in, and no harness changes that.",
                self.rule, self.detail
            ),
        }
    }
}

type R = Result<(), Refusal>;

const DYN: char = '\u{1}'; // placeholder for a command substitution inside a word
const LIT_DOLLAR: char = '\u{2}'; // a `$` that must not expand (single-quoted or escaped)

// ---------------------------------------------------------------------------
// Path classification
// ---------------------------------------------------------------------------

/// Is this (already normalised) path a secret? Component-based: `.gitignore`, `.github`,
/// `CLAUDE.md`, `.keyboard` are not; `.ssh/known_hosts`, `x/id_rsa`, `a.pem` are.
pub fn classify(path: &Path) -> Option<&'static str> {
    let comps: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    classify_components(&comps)
}

fn classify_components(comps: &[String]) -> Option<&'static str> {
    let last = comps.last()?;
    if last.ends_with(".pub") {
        return None;
    }
    for (i, c) in comps.iter().enumerate() {
        match c.as_str() {
            ".ssh" | ".aws" | ".gnupg" | ".password-store" | "keyrings" | ".kube" | ".azure" => {
                return Some("a credential directory")
            }
            "secrets" | ".secrets" => return Some("a secrets directory"),
            ".docker" if comps.get(i + 1).map(String::as_str) == Some("config.json") => {
                return Some("the docker registry credentials")
            }
            "gh" if comps.get(i + 1).map(String::as_str) == Some("hosts.yml") => {
                return Some("the gh CLI token file")
            }
            "gcloud" if i > 0 && comps[i - 1] == ".config" => return Some("gcloud credentials"),
            _ => {}
        }
    }
    if last == "environ" && comps.iter().any(|c| c == "proc") {
        return Some("a process environment");
    }
    if matches!(
        last.as_str(),
        ".netrc"
            | ".pgpass"
            | ".git-credentials"
            | ".npmrc"
            | ".pypirc"
            | ".boto"
            | ".s3cfg"
            | ".vault-token"
    ) {
        return Some("a credential file");
    }
    if last.starts_with(".env")
        && ![".example", ".sample", ".template", ".dist", ".defaults"]
            .iter()
            .any(|s| last.ends_with(s))
    {
        return Some("an environment file");
    }
    if last.ends_with(".env") {
        return Some("an environment file");
    }
    if [
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".keystore",
        ".jks",
        ".ppk",
        ".kdbx",
        ".secret",
        ".secrets",
    ]
    .iter()
    .any(|s| last.ends_with(s))
    {
        return Some("a key or secret file");
    }
    if last.starts_with("id_") {
        return Some("an ssh private key");
    }
    if last.contains("credentials") {
        return Some("a credentials file");
    }
    if last.starts_with("client_secret") {
        return Some("an oauth client secret");
    }
    if let Some((stem, ext)) = last.rsplit_once('.') {
        if stem == "secrets"
            && matches!(
                ext,
                "yaml" | "yml" | "json" | "toml" | "txt" | "ini" | "enc"
            )
        {
            return Some("a secrets file");
        }
    }
    None
}

fn secret_var_name(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    [
        "KEY",
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "CREDENTIAL",
        "PRIVATE",
        "COOKIE",
        "AUTH",
    ]
    .iter()
    .any(|s| n.contains(s))
        && !matches!(n.as_str(), "SSH_AUTH_SOCK" | "KEYBOARD" | "XDG_KEYMAP")
}

fn lexical(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Tokeniser
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct Word {
    text: String,
    dynamic: bool,
    quoted: bool,
}

#[derive(Debug, Default)]
struct Seg {
    words: Vec<Word>,
    redirs: Vec<(String, Word)>,
}

#[derive(Debug, Default)]
struct Parsed {
    segs: Vec<Seg>,
    subs: Vec<String>,
}

fn matching_paren(c: &[char], mut i: usize) -> Result<usize, String> {
    // `i` is just past the opening paren; returns the index of the matching `)`.
    let mut depth = 1;
    while i < c.len() {
        match c[i] {
            '\\' => i += 1,
            '\'' => {
                i += 1;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
            }
            '"' => {
                i += 1;
                while i < c.len() && c[i] != '"' {
                    if c[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    Err("unbalanced parenthesis".into())
}

fn ansi_c(c: &[char], mut i: usize, out: &mut String) -> Result<usize, String> {
    // `i` is just past `$'`; decode until the closing quote.
    while i < c.len() {
        match c[i] {
            '\'' => return Ok(i + 1),
            '\\' if i + 1 < c.len() => {
                i += 1;
                match c[i] {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'x' => {
                        let hex: String = c[i + 1..]
                            .iter()
                            .take(2)
                            .take_while(|h| h.is_ascii_hexdigit())
                            .collect();
                        i += hex.len();
                        if let Ok(b) = u8::from_str_radix(&hex, 16) {
                            out.push(b as char);
                        }
                    }
                    d if d.is_digit(8) => {
                        let oct: String = c[i..]
                            .iter()
                            .take(3)
                            .take_while(|h| h.is_digit(8))
                            .collect();
                        i += oct.len() - 1;
                        if let Ok(b) = u8::from_str_radix(&oct, 8) {
                            out.push(b as char);
                        }
                    }
                    '$' => out.push(LIT_DOLLAR),
                    other => out.push(other),
                }
                i += 1;
            }
            '$' => {
                out.push(LIT_DOLLAR);
                i += 1;
            }
            ch => {
                out.push(ch);
                i += 1;
            }
        }
    }
    Err("unterminated $'...'".into())
}

/// Substitutions inside a heredoc body that is not quoted.
fn body_subs(body: &str, subs: &mut Vec<String>) -> Result<(), String> {
    let c: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '\\' {
            i += 2;
            continue;
        }
        if c[i] == '$' && c.get(i + 1) == Some(&'(') {
            let end = matching_paren(&c, i + 2)?;
            subs.push(c[i + 2..end].iter().collect());
            i = end + 1;
            continue;
        }
        if c[i] == '`' {
            let mut j = i + 1;
            while j < c.len() && c[j] != '`' {
                j += 1;
            }
            if j >= c.len() {
                return Err("unterminated backtick".into());
            }
            subs.push(c[i + 1..j].iter().collect());
            i = j + 1;
            continue;
        }
        i += 1;
    }
    Ok(())
}

fn tokenize(src: &str) -> Result<Parsed, String> {
    let c: Vec<char> = src.chars().collect();
    let mut p = Parsed::default();
    let mut seg = Seg::default();
    let mut word: Option<Word> = None;
    let mut redir: Option<String> = None;
    let mut heredocs: Vec<(String, bool, bool)> = Vec::new();
    let mut i = 0;

    macro_rules! flush_word {
        () => {
            if let Some(w) = word.take() {
                if let Some(op) = redir.take() {
                    if op.starts_with("<<") && op != "<<<" {
                        heredocs.push((w.text.clone(), w.quoted, op == "<<-"));
                    } else {
                        seg.redirs.push((op, w));
                    }
                } else {
                    seg.words.push(w);
                }
            }
        };
    }
    macro_rules! flush_seg {
        () => {
            flush_word!();
            if redir.is_some() {
                return Err("redirection without a target".into());
            }
            let done = std::mem::take(&mut seg);
            if !done.words.is_empty() || !done.redirs.is_empty() {
                p.segs.push(done);
            }
        };
    }
    macro_rules! w {
        () => {
            word.get_or_insert_with(Word::default)
        };
    }

    while i < c.len() {
        let ch = c[i];
        match ch {
            ' ' | '\t' | '\r' => {
                flush_word!();
                i += 1;
            }
            '\n' => {
                flush_seg!();
                i += 1;
                for (delim, quoted, strip) in std::mem::take(&mut heredocs) {
                    let mut body = String::new();
                    let mut closed = false;
                    while i < c.len() {
                        let mut j = i;
                        while j < c.len() && c[j] != '\n' {
                            j += 1;
                        }
                        let line: String = c[i..j].iter().collect();
                        i = (j + 1).min(c.len());
                        let cmp = if strip {
                            line.trim_start_matches('\t')
                        } else {
                            line.as_str()
                        };
                        if cmp == delim {
                            closed = true;
                            break;
                        }
                        body.push_str(&line);
                        body.push('\n');
                    }
                    if !closed {
                        return Err("unterminated heredoc".into());
                    }
                    if !quoted {
                        body_subs(&body, &mut p.subs)?;
                    }
                }
            }
            '#' if word.is_none() => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            ';' | '|' | '(' | ')' => {
                flush_seg!();
                i += 1;
            }
            '&' if c.get(i + 1) != Some(&'>') => {
                flush_seg!();
                i += 1;
            }
            '<' | '>' | '&' => {
                if (ch == '<' || ch == '>') && c.get(i + 1) == Some(&'(') {
                    let end = matching_paren(&c, i + 2)?;
                    p.subs.push(c[i + 2..end].iter().collect());
                    let wd = w!();
                    wd.dynamic = true;
                    wd.text.push(DYN);
                    i = end + 1;
                    continue;
                }
                if word.as_ref().map_or(false, |w| {
                    !w.quoted && !w.text.is_empty() && w.text.chars().all(|d| d.is_ascii_digit())
                }) {
                    word = None; // `2>file`: the fd number, not an argument
                } else {
                    flush_word!();
                }
                let mut op = String::new();
                while i < c.len() && matches!(c[i], '<' | '>' | '&' | '|') && op.len() < 3 {
                    if c[i] == '|' && !op.ends_with('>') {
                        break;
                    }
                    op.push(c[i]);
                    i += 1;
                }
                if redir.is_some() {
                    return Err("two redirections in a row".into());
                }
                redir = Some(op);
            }
            '{' | '}' if word.is_none() && c.get(i + 1).map_or(true, |n| n.is_whitespace()) => {
                flush_seg!();
                i += 1;
            }
            '\\' => {
                match c.get(i + 1) {
                    Some('\n') => {}
                    Some('$') => w!().text.push(LIT_DOLLAR),
                    Some(&n) => w!().text.push(n),
                    None => return Err("trailing backslash".into()),
                }
                w!().quoted = true;
                i += 2;
            }
            '\'' => {
                w!().quoted = true;
                i += 1;
                let mut closed = false;
                while i < c.len() {
                    if c[i] == '\'' {
                        closed = true;
                        i += 1;
                        break;
                    }
                    w!().text.push(if c[i] == '$' { LIT_DOLLAR } else { c[i] });
                    i += 1;
                }
                if !closed {
                    return Err("unterminated single quote".into());
                }
            }
            '"' => {
                w!().quoted = true;
                i += 1;
                let mut closed = false;
                while i < c.len() {
                    match c[i] {
                        '"' => {
                            closed = true;
                            i += 1;
                            break;
                        }
                        '\\' if i + 1 < c.len() => {
                            match c[i + 1] {
                                '$' => w!().text.push(LIT_DOLLAR),
                                '`' | '"' | '\\' => w!().text.push(c[i + 1]),
                                '\n' => {}
                                n => {
                                    w!().text.push('\\');
                                    w!().text.push(n);
                                }
                            }
                            i += 2;
                        }
                        '$' if c.get(i + 1) == Some(&'(') => {
                            let end = matching_paren(&c, i + 2)?;
                            p.subs.push(c[i + 2..end].iter().collect());
                            let wd = w!();
                            wd.dynamic = true;
                            wd.text.push(DYN);
                            i = end + 1;
                        }
                        '`' => {
                            let mut j = i + 1;
                            while j < c.len() && c[j] != '`' {
                                j += if c[j] == '\\' { 2 } else { 1 };
                            }
                            if j >= c.len() {
                                return Err("unterminated backtick".into());
                            }
                            p.subs.push(c[i + 1..j].iter().collect());
                            let wd = w!();
                            wd.dynamic = true;
                            wd.text.push(DYN);
                            i = j + 1;
                        }
                        d => {
                            w!().text.push(d);
                            i += 1;
                        }
                    }
                }
                if !closed {
                    return Err("unterminated double quote".into());
                }
            }
            '`' => {
                let mut j = i + 1;
                while j < c.len() && c[j] != '`' {
                    j += if c[j] == '\\' { 2 } else { 1 };
                }
                if j >= c.len() {
                    return Err("unterminated backtick".into());
                }
                p.subs.push(c[i + 1..j].iter().collect());
                let wd = w!();
                wd.dynamic = true;
                wd.text.push(DYN);
                i = j + 1;
            }
            '$' => match c.get(i + 1) {
                Some('(') => {
                    let end = matching_paren(&c, i + 2)?;
                    p.subs.push(c[i + 2..end].iter().collect());
                    let wd = w!();
                    wd.dynamic = true;
                    wd.text.push(DYN);
                    i = end + 1;
                }
                Some('\'') => {
                    w!().quoted = true;
                    let mut s = String::new();
                    i = ansi_c(&c, i + 2, &mut s)?;
                    w!().text.push_str(&s);
                }
                Some('"') => {
                    i += 1; // `$"..."` is a double-quoted string
                }
                Some('{') => {
                    let mut j = i + 2;
                    while j < c.len() && c[j] != '}' {
                        j += 1;
                    }
                    if j >= c.len() {
                        return Err("unterminated ${".into());
                    }
                    let inner: String = c[i + 2..j].iter().collect();
                    let simple = !inner.is_empty()
                        && inner.chars().all(|x| x.is_ascii_alphanumeric() || x == '_');
                    let wd = w!();
                    if simple {
                        wd.text.push_str(&format!("${{{inner}}}"));
                    } else {
                        wd.dynamic = true;
                        wd.text.push(DYN);
                    }
                    i = j + 1;
                }
                _ => {
                    w!().text.push('$');
                    i += 1;
                }
            },
            other => {
                w!().text.push(other);
                i += 1;
            }
        }
    }
    flush_seg!();
    if !heredocs.is_empty() {
        return Err("heredoc with no body".into());
    }
    Ok(p)
}

// ---------------------------------------------------------------------------
// Analysis
// ---------------------------------------------------------------------------

const INERT: &[&str] = &[
    "ls", "dir", "vdir", "tree", "eza", "exa", "test", "[", "[[", "stat", "realpath", "readlink",
    "basename", "dirname", "echo", "printf", "true", "false", "pwd", "cd", "pushd", "popd", "type",
    "which", ":", "wait", "sleep", "date", "id", "whoami", "uname", "hostname", "exit", "return",
    "break", "continue", "shift", "unset", "alias", "read", "mkdir",
];

const READERS: &[&str] = &[
    "cat",
    "tac",
    "nl",
    "head",
    "tail",
    "less",
    "more",
    "most",
    "bat",
    "batcat",
    "view",
    "vi",
    "vim",
    "nvim",
    "nano",
    "emacs",
    "od",
    "hexdump",
    "xxd",
    "strings",
    "base64",
    "base32",
    "basenc",
    "uuencode",
    "cut",
    "sort",
    "uniq",
    "paste",
    "join",
    "tee",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "ag",
    "ack",
    "sed",
    "awk",
    "gawk",
    "mawk",
    "jq",
    "yq",
    "cp",
    "mv",
    "ln",
    "install",
    "scp",
    "rsync",
    "sftp",
    "curl",
    "wget",
    "zip",
    "tar",
    "gzip",
    "bzip2",
    "xz",
    "zcat",
    "7z",
    "split",
    "openssl",
    "gpg",
    "gpg2",
    "ssh-add",
    "ssh-keygen",
    "diff",
    "cmp",
    "comm",
    "wc",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "sha512sum",
    "b2sum",
    "cksum",
    "file",
    "source",
    ".",
    "xclip",
    "xsel",
    "pbcopy",
    "wl-copy",
    "column",
    "fold",
    "fmt",
    "rev",
    "shuf",
    "tr",
    "expand",
    "pr",
    "printenv",
    "dd",
    "git-credential",
];

const RECURSIVE: &[&str] = &[
    "grep", "egrep", "fgrep", "rg", "ag", "ack", "cp", "mv", "tar", "zip", "rsync", "scp", "7z",
    "sftp",
];
const PATTERN_FIRST: &[&str] = &[
    "grep", "egrep", "fgrep", "rg", "ag", "ack", "sed", "awk", "gawk", "mawk", "jq", "yq",
];
const INTERPRETERS: &[&str] = &[
    "python", "python2", "python3", "perl", "ruby", "node", "nodejs", "deno", "bun", "php", "lua",
    "luajit", "tclsh", "rscript", "julia", "pwsh", "expect", "awk", "gawk", "mawk", "sed",
];
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "ash", "fish"];
const ENV_OK: &[&str] = &[
    "HOME",
    "PWD",
    "OLDPWD",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "SHELL",
    "HOSTNAME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
];
const NEEDLES: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "id_dsa",
    ".netrc",
    ".pgpass",
    ".git-credentials",
    "credentials",
    "/proc/self/environ",
    ".pem",
    "hosts.yml",
    "keyrings",
    "secrets/",
    ".kube/config",
    ".docker/config",
    ".npmrc",
    ".vault-token",
    "client_secret",
];

#[derive(Clone, Debug)]
enum Expanded {
    Dynamic,
    Values(Vec<String>),
}

struct Analyzer {
    home: PathBuf,
    cwds: Vec<PathBuf>,
    cwd_unknown: bool,
    vars: HashMap<String, Option<Vec<String>>>,
    budget: usize,
}

const MAX_DEPTH: usize = 6;
const MAX_FANOUT: usize = 64;

fn basename(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

fn is_assignment(t: &str) -> Option<(&str, &str)> {
    let eq = t.find('=')?;
    let name = &t[..eq];
    let ok = !name.is_empty()
        && name
            .chars()
            .next()
            .map_or(false, |c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    ok.then(|| (name, &t[eq + 1..]))
}

fn var_names(text: &str) -> Vec<String> {
    let c: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '$' {
            let (start, brace) = if c.get(i + 1) == Some(&'{') {
                (i + 2, true)
            } else {
                (i + 1, false)
            };
            let mut j = start;
            while j < c.len() && (c[j].is_ascii_alphanumeric() || c[j] == '_') {
                j += 1;
            }
            if j > start {
                out.push(c[start..j].iter().collect());
            }
            i = if brace { j + 1 } else { j };
        } else {
            i += 1;
        }
    }
    out
}

fn brace_expand(s: &str, out: &mut Vec<String>) {
    if out.len() >= MAX_FANOUT {
        return;
    }
    let c: Vec<char> = s.chars().collect();
    let Some(open) = c.iter().position(|&x| x == '{') else {
        out.push(s.to_string());
        return;
    };
    let mut depth = 0;
    let mut close = None;
    let mut commas = Vec::new();
    for (k, &x) in c.iter().enumerate().skip(open) {
        match x {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(k);
                    break;
                }
            }
            ',' if depth == 1 => commas.push(k),
            _ => {}
        }
    }
    let (Some(close), false) = (close, commas.is_empty()) else {
        out.push(s.to_string());
        return;
    };
    let pre: String = c[..open].iter().collect();
    let post: String = c[close + 1..].iter().collect();
    let mut start = open + 1;
    let mut cuts = commas.clone();
    cuts.push(close);
    for end in cuts {
        let alt: String = c[start..end].iter().collect();
        brace_expand(&format!("{pre}{alt}{post}"), out);
        start = end + 1;
    }
}

fn glob_match(pat: &[char], name: &[char]) -> bool {
    match pat.first() {
        None => name.is_empty(),
        Some('*') => (0..=name.len()).any(|k| glob_match(&pat[1..], &name[k..])),
        Some('?') => !name.is_empty() && glob_match(&pat[1..], &name[1..]),
        Some('[') => {
            let Some(end) = pat.iter().skip(1).position(|&x| x == ']').map(|e| e + 1) else {
                return !name.is_empty() && name[0] == '[' && glob_match(&pat[1..], &name[1..]);
            };
            let Some(&n) = name.first() else { return false };
            let set = &pat[1..end];
            let (neg, set) = match set.first() {
                Some('!') | Some('^') => (true, &set[1..]),
                _ => (false, set),
            };
            let mut hit = false;
            let mut k = 0;
            while k < set.len() {
                if k + 2 < set.len() && set[k + 1] == '-' {
                    hit |= set[k] <= n && n <= set[k + 2];
                    k += 3;
                } else {
                    hit |= set[k] == n;
                    k += 1;
                }
            }
            hit != neg && glob_match(&pat[end + 1..], &name[1..])
        }
        Some(&p) => !name.is_empty() && p == name[0] && glob_match(&pat[1..], &name[1..]),
    }
}

impl Analyzer {
    fn deny<T>(&self, rule: &'static str, detail: impl Into<String>) -> Result<T, Refusal> {
        Err(Refusal::new(rule, detail))
    }

    // ---- expansion -------------------------------------------------------

    fn lookup(&self, name: &str) -> Option<Vec<String>> {
        match self.vars.get(name) {
            Some(Some(v)) => Some(v.clone()),
            Some(None) => None,
            None if ENV_OK.contains(&name) => Some(vec![std::env::var(name).unwrap_or_default()]),
            None if name.chars().all(|c| c.is_ascii_digit()) => None,
            None => None,
        }
    }

    fn expand(&mut self, w: &Word) -> Expanded {
        if w.dynamic {
            return Expanded::Dynamic;
        }
        // variables
        let c: Vec<char> = w.text.chars().collect();
        let mut forms: Vec<String> = vec![String::new()];
        let mut i = 0;
        while i < c.len() {
            if c[i] == '$' {
                let (start, brace) = if c.get(i + 1) == Some(&'{') {
                    (i + 2, true)
                } else {
                    (i + 1, false)
                };
                let mut j = start;
                while j < c.len() && (c[j].is_ascii_alphanumeric() || c[j] == '_') {
                    j += 1;
                }
                if j == start {
                    if matches!(c.get(i + 1), Some('?') | Some('$')) {
                        for f in forms.iter_mut() {
                            f.push('0');
                        }
                        i += 2;
                        continue;
                    }
                    if matches!(
                        c.get(i + 1),
                        Some('@') | Some('*') | Some('#') | Some('!') | Some('-')
                    ) {
                        return Expanded::Dynamic;
                    }
                    for f in forms.iter_mut() {
                        f.push('$');
                    }
                    i += 1;
                    continue;
                }
                let name: String = c[start..j].iter().collect();
                let Some(vals) = self.lookup(&name) else {
                    return Expanded::Dynamic;
                };
                let mut next = Vec::new();
                for f in &forms {
                    for v in &vals {
                        next.push(format!("{f}{v}"));
                        if next.len() > MAX_FANOUT {
                            return Expanded::Dynamic;
                        }
                    }
                }
                forms = next;
                i = if brace { j + 1 } else { j };
            } else {
                for f in forms.iter_mut() {
                    f.push(if c[i] == LIT_DOLLAR { '$' } else { c[i] });
                }
                i += 1;
            }
        }
        let mut braced = Vec::new();
        for f in forms {
            brace_expand(&f, &mut braced);
        }
        let mut out = Vec::new();
        for f in braced {
            let f = self.tilde(&f);
            if f.contains(['*', '?', '[']) {
                match self.glob(&f) {
                    Some(m) => out.extend(m),
                    None => return Expanded::Dynamic,
                }
            }
            out.push(f);
            if out.len() > MAX_FANOUT * 4 {
                return Expanded::Dynamic;
            }
        }
        Expanded::Values(out)
    }

    fn tilde(&self, s: &str) -> String {
        if s == "~" {
            return self.home.to_string_lossy().into_owned();
        }
        if let Some(rest) = s.strip_prefix("~/") {
            return format!("{}/{rest}", self.home.to_string_lossy());
        }
        if let Some(rest) = s.strip_prefix('~') {
            if let Some((user, tail)) = rest.split_once('/') {
                if !user.is_empty()
                    && user
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    return format!("/home/{user}/{tail}");
                }
            }
        }
        s.to_string()
    }

    /// Shell glob expansion within a budget. `None` = over budget (caller fails closed).
    fn glob(&mut self, pattern: &str) -> Option<Vec<String>> {
        let abs = pattern.starts_with('/');
        let bases: Vec<PathBuf> = if abs {
            vec![PathBuf::from("/")]
        } else {
            self.cwds.clone()
        };
        let comps: Vec<&str> = pattern.split('/').filter(|c| !c.is_empty()).collect();
        let mut out = Vec::new();
        for base in bases {
            let mut frontier = vec![(base.clone(), PathBuf::new())];
            for comp in &comps {
                let mut next = Vec::new();
                for (full, shown) in &frontier {
                    if !comp.contains(['*', '?', '[']) {
                        next.push((full.join(comp), shown.join(comp)));
                        continue;
                    }
                    let Ok(rd) = std::fs::read_dir(full) else {
                        continue;
                    };
                    let pat: Vec<char> = comp.chars().collect();
                    for e in rd.flatten() {
                        if self.budget == 0 {
                            return None;
                        }
                        self.budget -= 1;
                        let name = e.file_name().to_string_lossy().into_owned();
                        if name.starts_with('.') && !comp.starts_with('.') {
                            continue; // a shell glob does not match a leading dot implicitly
                        }
                        let nc: Vec<char> = name.chars().collect();
                        if glob_match(&pat, &nc) {
                            next.push((e.path(), shown.join(&name)));
                        }
                    }
                }
                frontier = next;
            }
            for (_, shown) in frontier {
                let s = if abs {
                    format!("/{}", shown.to_string_lossy())
                } else {
                    shown.to_string_lossy().into_owned()
                };
                out.push(s);
            }
        }
        Some(out)
    }

    // ---- path checks -----------------------------------------------------

    fn candidates(&self, s: &str) -> Vec<PathBuf> {
        let p = Path::new(s);
        let bases: Vec<PathBuf> = if p.is_absolute() {
            vec![PathBuf::new()]
        } else {
            self.cwds.clone()
        };
        let mut out = Vec::new();
        for b in bases {
            let joined = if p.is_absolute() {
                p.to_path_buf()
            } else {
                b.join(p)
            };
            let lex = lexical(&joined);
            if let Ok(real) = std::fs::canonicalize(&lex) {
                if real != lex {
                    out.push(real);
                }
            }
            out.push(lex);
        }
        out
    }

    fn exists_anywhere(&self, s: &str) -> bool {
        self.candidates(s).iter().any(|p| p.exists())
    }

    fn is_file_anywhere(&self, s: &str) -> bool {
        self.candidates(s).iter().any(|p| p.is_file())
    }

    fn is_home_ancestor(&self, p: &Path) -> bool {
        self.home.starts_with(p)
    }

    /// Check one operand string. `reader` = the command prints/copies content.
    fn check_operand(&self, raw: &str, reader: bool, recursive: bool) -> R {
        let mut parts: Vec<&str> = vec![raw];
        for sep in ['=', ':', '@', ','] {
            if raw.contains(sep) {
                parts.extend(raw.split(sep));
            }
        }
        for part in parts {
            let part = part.trim_start_matches(['@', '<']);
            if part.is_empty() || part == "-" || part == "/dev/null" {
                continue;
            }
            if part.contains(char::is_whitespace) && !reader {
                continue; // a message or script text, not a path
            }
            let bare = !part.contains('/') && !part.starts_with('~');
            if bare && !reader && !part.starts_with('.') && !self.is_file_anywhere(part) {
                continue; // `cargo test secrets` names a test or a directory, not a file
            }
            for cand in self.candidates(&self.tilde(part)) {
                if let Some(what) = classify(&cand) {
                    return self.deny("secret-path", format!("`{part}` is {what}."));
                }
                if let Some(family) = session_io::classify(&cand, &self.home) {
                    return Err(Refusal::session_transcript(
                        "session-transcript",
                        format!(
                            "`{part}` is inside the {family} session transcript tree. {}",
                            session_io::alternative(family)
                        ),
                    ));
                }
                if let Some(family) = session_io::classify_scatter(&cand, &self.home) {
                    return Err(Refusal::memory_scatter(
                        "memory-scatter",
                        format!(
                            "`{part}` is inside the {family}, a harness's own scattered memory \
                             location. {}",
                            session_io::scatter_route(family)
                        ),
                    ));
                }
                if reader && recursive && cand.is_dir() && self.is_home_ancestor(&cand) {
                    return self.deny(
                        "recursive-over-home",
                        format!("`{part}` contains the home directory, so a recursive read would reach credential files."),
                    );
                }
            }
        }
        Ok(())
    }

    /// The session-transcript floor for one operand string. A transcript tree is refused however
    /// the command reaches it: as a file, as a directory to walk, or as the root of a watcher.
    fn check_session_operand(&self, raw: &str) -> R {
        for cand in self.candidates(&self.tilde(raw)) {
            if let Some(family) = session_io::classify(&cand, &self.home) {
                return Err(Refusal::session_transcript(
                    "session-transcript",
                    format!(
                        "`{raw}` is inside the {family} session transcript tree. {}",
                        session_io::alternative(family)
                    ),
                ));
            }
            if let Some(family) = session_io::classify_scatter(&cand, &self.home) {
                return Err(Refusal::memory_scatter(
                    "memory-scatter",
                    format!(
                        "`{raw}` is inside the {family}, a harness's own scattered memory \
                         location. {}",
                        session_io::scatter_route(family)
                    ),
                ));
            }
        }
        Ok(())
    }

    fn check_redirs(&mut self, redirs: &[(String, Word)]) -> R {
        for (op, w) in redirs {
            if op == "<<<" || op.ends_with('&') && !op.starts_with('&') {
                if op == "<<<" {
                    continue;
                }
            }
            let reads = op.contains('<');
            match self.expand(w) {
                Expanded::Dynamic => {
                    if reads {
                        return self.deny(
                            "dynamic-operand",
                            "input redirection from a path that cannot be resolved.",
                        );
                    }
                }
                Expanded::Values(vs) => {
                    for v in vs {
                        if v.chars().all(|c| c.is_ascii_digit() || c == '-') {
                            continue; // `2>&1`
                        }
                        self.check_operand(&v, true, false)?;
                    }
                }
            }
        }
        Ok(())
    }

    // ---- commands --------------------------------------------------------

    fn analyze(&mut self, cmd: &str, depth: usize) -> R {
        if depth > MAX_DEPTH {
            return self.deny("too-deep", "command nesting is too deep to verify.");
        }
        let parsed = tokenize(cmd).map_err(|e| {
            Refusal::new(
                "unparseable",
                format!("the command could not be parsed ({e}); refused fail-closed."),
            )
        })?;
        for sub in &parsed.subs {
            self.analyze(sub, depth + 1)?;
        }
        for seg in parsed.segs {
            self.analyze_seg(seg, depth)?;
        }
        Ok(())
    }

    fn analyze_seg(&mut self, seg: Seg, depth: usize) -> R {
        self.check_redirs(&seg.redirs)?;
        let mut words = seg.words;
        // reserved words
        while let Some(w) = words.first() {
            if matches!(
                w.text.as_str(),
                "do" | "then"
                    | "else"
                    | "elif"
                    | "if"
                    | "while"
                    | "until"
                    | "!"
                    | "time"
                    | "{"
                    | "}"
                    | "function"
            ) && !w.quoted
            {
                words.remove(0);
            } else {
                break;
            }
        }
        let Some(first) = words.first() else {
            return Ok(());
        };
        if matches!(first.text.as_str(), "done" | "fi" | "esac" | "case") {
            return Ok(());
        }
        if first.text == "for" || first.text == "select" {
            if words.len() >= 2 {
                let var = words[1].text.clone();
                let mut vals = Vec::new();
                let mut dynamic = words.get(2).map_or(true, |w| w.text != "in");
                for w in words.iter().skip(3) {
                    match self.expand(w) {
                        Expanded::Dynamic => dynamic = true,
                        Expanded::Values(v) => vals.extend(v),
                    }
                }
                self.vars.insert(
                    var,
                    if dynamic || vals.len() > MAX_FANOUT {
                        None
                    } else {
                        Some(vals)
                    },
                );
            }
            return Ok(());
        }
        // leading assignments
        let mut k = 0;
        while k < words.len() {
            let Some((name, value)) = is_assignment(&words[k].text) else {
                break;
            };
            let name = name.to_string();
            let vw = Word {
                text: value.to_string(),
                dynamic: words[k].dynamic,
                quoted: words[k].quoted,
            };
            let ex = self.expand(&vw);
            self.vars.insert(
                name,
                match ex {
                    Expanded::Dynamic => None,
                    Expanded::Values(v) => Some(v),
                },
            );
            k += 1;
        }
        let words: Vec<Word> = words.into_iter().skip(k).collect();
        if words.is_empty() {
            return Ok(());
        }
        self.run_words(words, false, depth)
    }

    fn name_of(&mut self, w: &Word) -> Result<String, Refusal> {
        match self.expand(w) {
            Expanded::Values(v) if !v.is_empty() => Ok(basename(&v[0]).to_ascii_lowercase()),
            _ => self.deny(
                "dynamic-command",
                "the program to run cannot be resolved, so its operands cannot be judged.",
            ),
        }
    }

    /// Run `words` (command + args) with wrappers stripped. `stdin_dyn`: an operand list arrives on stdin (xargs).
    fn run_words(&mut self, mut words: Vec<Word>, stdin_dyn: bool, depth: usize) -> R {
        if depth > MAX_DEPTH {
            return self.deny("too-deep", "command nesting is too deep to verify.");
        }
        let name = self.name_of(&words[0])?;
        let args: Vec<Word> = words.drain(1..).collect();
        let tail = |from: usize| args.iter().skip(from).cloned().collect::<Vec<_>>();

        match name.as_str() {
            "env" => {
                let mut i = 0;
                while i < args.len() {
                    let t = args[i].text.as_str();
                    if t == "-u" || t == "-C" || t == "--chdir" || t == "--unset" {
                        i += 2;
                    } else if t == "-S" || t == "--split-string" {
                        let s = args.get(i + 1).cloned().unwrap_or_default();
                        return match self.expand(&s) {
                            Expanded::Values(v) if !v.is_empty() => self.analyze(&v[0], depth + 1),
                            _ => self.deny(
                                "dynamic-command",
                                "env -S with a string that cannot be resolved.",
                            ),
                        };
                    } else if t.starts_with('-') && t.len() > 1 {
                        i += 1;
                    } else if let Some((n, v)) = is_assignment(t) {
                        let vw = Word {
                            text: v.to_string(),
                            dynamic: args[i].dynamic,
                            quoted: args[i].quoted,
                        };
                        let ex = self.expand(&vw);
                        self.vars.insert(
                            n.to_string(),
                            match ex {
                                Expanded::Dynamic => None,
                                Expanded::Values(v) => Some(v),
                            },
                        );
                        i += 1;
                    } else {
                        break;
                    }
                }
                if i >= args.len() {
                    return self.deny("env-dump", "`env` with no command prints the whole environment, which carries secrets.");
                }
                return self.run_words(tail(i), stdin_dyn, depth + 1);
            }
            "command" | "builtin" | "exec" | "nohup" | "time" | "setsid" | "chronic"
            | "unbuffer" | "busybox" | "nice" | "ionice" | "timeout" | "stdbuf" | "flock"
            | "watch" => {
                let value_flags: &[&str] = match name.as_str() {
                    "nice" => &["-n", "--adjustment"],
                    "ionice" => &["-c", "-n", "-p"],
                    "timeout" => &["-s", "-k", "--signal", "--kill-after"],
                    "stdbuf" => &["-i", "-o", "-e"],
                    "watch" => &["-n", "--interval", "-d"],
                    _ => &[],
                };
                let mut i = 0;
                while i < args.len() && args[i].text.starts_with('-') && args[i].text.len() > 1 {
                    if matches!(args[i].text.as_str(), "-v" | "-V") && name == "command" {
                        return Ok(());
                    }
                    i += if value_flags.contains(&args[i].text.as_str()) {
                        2
                    } else {
                        1
                    };
                }
                if name == "timeout" || name == "flock" {
                    i += 1; // DURATION / lockfile
                }
                if i >= args.len() {
                    return Ok(());
                }
                return self.run_words(tail(i), stdin_dyn, depth + 1);
            }
            "eval" => {
                let mut joined = Vec::new();
                for a in &args {
                    match self.expand(a) {
                        Expanded::Values(v) if !v.is_empty() => joined.push(v[0].clone()),
                        _ => {
                            return self.deny(
                                "dynamic-command",
                                "eval of a string that cannot be resolved.",
                            )
                        }
                    }
                }
                return self.analyze(&joined.join(" "), depth + 1);
            }
            n if SHELLS.contains(&n) => {
                let mut i = 0;
                while i < args.len() {
                    let t = args[i].text.clone();
                    if t.starts_with('-') && !t.starts_with("--") && t.len() > 1 {
                        i += 1;
                        if t.contains('c') {
                            let Some(s) = args.get(i) else { return Ok(()) };
                            return match self.expand(s) {
                                Expanded::Values(v) if !v.is_empty() => {
                                    self.analyze(&v[0], depth + 1)
                                }
                                _ => self.deny(
                                    "dynamic-command",
                                    "a shell -c string that cannot be resolved.",
                                ),
                            };
                        }
                    } else if t.starts_with("--") {
                        i += 1;
                    } else {
                        break;
                    }
                }
                // `bash script.sh`: a path operand like any other, checked below.
            }
            "xargs" | "parallel" => {
                let mut i = 0;
                while i < args.len() && args[i].text.starts_with('-') && args[i].text.len() > 1 {
                    let t = args[i].text.as_str();
                    if matches!(
                        t,
                        "-I" | "-n" | "-P" | "-d" | "-E" | "-L" | "-s" | "-a" | "-j"
                    ) {
                        if t == "-a" {
                            if let Expanded::Values(v) =
                                self.expand(args.get(i + 1).unwrap_or(&Word::default()))
                            {
                                for x in v {
                                    self.check_operand(&x, true, false)?;
                                }
                            }
                        }
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                if i >= args.len() {
                    return Ok(());
                }
                return self.run_words(tail(i), true, depth + 1);
            }
            "find" | "fd" => {
                // names only is a listing; -exec/-ok run a command per match.
                let mut i = 0;
                while i < args.len() {
                    if matches!(
                        args[i].text.as_str(),
                        "-exec" | "-execdir" | "-ok" | "-okdir" | "-x" | "-X"
                    ) {
                        let mut group = Vec::new();
                        i += 1;
                        while i < args.len()
                            && args[i].text != ";"
                            && args[i].text != "+"
                            && args[i].text != "\\;"
                        {
                            group.push(args[i].clone());
                            i += 1;
                        }
                        if !group.is_empty() {
                            self.run_words(group, true, depth + 1)?;
                        }
                    }
                    i += 1;
                }
                // The search root is the tree the walk covers. A walk over a transcript tree is
                // the manual read the session floor refuses, so the root is judged here even
                // though `find` prints only names.
                for a in &args {
                    if a.text.starts_with('-') {
                        continue;
                    }
                    if let Expanded::Values(vs) = self.expand(a) {
                        for v in vs {
                            self.check_session_operand(&v)?;
                        }
                    }
                }
                return Ok(());
            }
            "cd" | "pushd" => {
                if let Some(a) = args.iter().find(|a| !a.text.starts_with('-')) {
                    match self.expand(a) {
                        Expanded::Values(v) => {
                            for t in v {
                                for cand in self.candidates(&t) {
                                    if !self.cwds.contains(&cand) {
                                        self.cwds.push(cand);
                                    }
                                }
                            }
                        }
                        Expanded::Dynamic => self.cwd_unknown = true,
                    }
                }
                return Ok(());
            }
            "export" | "declare" | "typeset" | "readonly" | "local" => {
                let mut assigned = false;
                let mut dump = true;
                for a in &args {
                    if let Some((n, v)) = is_assignment(&a.text) {
                        let vw = Word {
                            text: v.to_string(),
                            dynamic: a.dynamic,
                            quoted: a.quoted,
                        };
                        let ex = self.expand(&vw);
                        self.vars.insert(
                            n.to_string(),
                            match ex {
                                Expanded::Dynamic => None,
                                Expanded::Values(v) => Some(v),
                            },
                        );
                        assigned = true;
                        dump = false;
                    } else if !a.text.starts_with('-') {
                        dump = false;
                    } else if a.text.contains('p') && !a.text.starts_with("--") {
                        return self.deny(
                            "env-dump",
                            format!("`{name} -p` prints the environment, which carries secrets."),
                        );
                    }
                }
                if dump && !assigned {
                    return self.deny("env-dump", format!("`{name}` with no variable names prints the environment, which carries secrets."));
                }
                return Ok(());
            }
            "set" => {
                if args.is_empty() {
                    return self.deny("env-dump", "`set` with no arguments prints every shell variable, which carries secrets.");
                }
                return Ok(());
            }
            "compgen" => {
                if args.iter().any(|a| a.text == "-v" || a.text == "-e") {
                    return self.deny("env-dump", "`compgen -v` enumerates the environment.");
                }
                return Ok(());
            }
            "read" => {
                for a in &args {
                    if !a.text.starts_with('-') {
                        self.vars.insert(a.text.clone(), None);
                    }
                }
                return Ok(());
            }
            "git" => return self.run_git(&name, &args, stdin_dyn),
            _ => {}
        }
        self.run_command(&name, &args, stdin_dyn)
    }

    fn run_git(&mut self, name: &str, args: &[Word], stdin_dyn: bool) -> R {
        // `git -C DIR` moves the directory the paths are relative to.
        let mut i = 0;
        while i < args.len() && args[i].text.starts_with('-') {
            if args[i].text == "-C" {
                if let Expanded::Values(v) =
                    self.expand(args.get(i + 1).unwrap_or(&Word::default()))
                {
                    for t in v {
                        for cand in self.candidates(&t) {
                            if !self.cwds.contains(&cand) {
                                self.cwds.push(cand);
                            }
                        }
                    }
                } else {
                    self.cwd_unknown = true;
                }
                i += 2;
            } else if matches!(
                args[i].text.as_str(),
                "-c" | "--git-dir" | "--work-tree" | "--namespace"
            ) {
                i += 2;
            } else {
                i += 1;
            }
        }
        self.run_command(name, args, stdin_dyn)
    }

    fn run_command(&mut self, name: &str, args: &[Word], stdin_dyn: bool) -> R {
        let texts: Vec<&str> = args.iter().map(|a| a.text.as_str()).collect();
        if let Some(what) = secret_command(name, &texts) {
            return self.deny("secret-command", format!("`{name}` {what}."));
        }
        let inert = INERT.contains(&name);
        let reader = READERS.contains(&name);
        // printing a secret-named variable is reading it
        if matches!(name, "echo" | "printf" | "print") || name == "printenv" {
            for a in args {
                if a.text.starts_with('-') && name != "printenv" {
                    continue;
                }
                let mut names = var_names(&a.text);
                if name == "printenv" && !a.text.starts_with('-') {
                    names.push(a.text.clone());
                }
                if let Some(n) = names.iter().find(|n| secret_var_name(n)) {
                    return self.deny(
                        "secret-variable",
                        format!("`{name}` would print the secret-bearing variable `{n}`."),
                    );
                }
            }
            if name == "printenv" && !args.iter().any(|a| !a.text.starts_with('-')) {
                return self.deny(
                    "env-dump",
                    "`printenv` with no names prints the whole environment, which carries secrets.",
                );
            }
        }
        if (reader || INTERPRETERS.contains(&name))
            && self.cwd_unknown
            && args.iter().any(|a| !a.text.starts_with('-'))
        {
            // relative operands cannot be resolved once the directory is dynamic
            let relative = args
                .iter()
                .any(|a| !a.text.starts_with(['-', '/', '~']) && !a.dynamic);
            if reader && relative && !PATTERN_FIRST.contains(&name) {
                return self.deny("dynamic-operand", "the working directory was changed to a path that cannot be resolved, so relative operands cannot be judged.");
            }
        }
        if stdin_dyn && reader {
            return self.deny("dynamic-operand", format!("`{name}` is fed operands from a pipeline or find/xargs that cannot be inspected."));
        }

        let grep_r = matches!(name, "grep" | "egrep" | "fgrep")
            && args.iter().any(|a| {
                let t = a.text.as_str();
                t == "--recursive"
                    || t == "--dereference-recursive"
                    || (t.starts_with('-')
                        && !t.starts_with("--")
                        && (t.contains('r') || t.contains('R')))
            });
        let recursive = (RECURSIVE.contains(&name) && !matches!(name, "grep" | "egrep" | "fgrep")
            || grep_r)
            || matches!(name, "cp" | "mv" | "scp" | "rsync" | "tar" | "zip");
        let has_e = args.iter().any(|a| {
            matches!(a.text.as_str(), "-e" | "-f" | "--regexp" | "--file")
                || (a.text.starts_with("-e") && a.text.len() > 2 && name != "sed")
        });
        let mut pattern_pending = PATTERN_FIRST.contains(&name) && !has_e;
        let skip_valued = [
            "-e",
            "--regexp",
            "-g",
            "--glob",
            "--iglob",
            "--include",
            "--exclude",
            "--exclude-dir",
            "-t",
            "--type",
            "-T",
        ];

        let mut positional_paths = 0usize;
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            let t = a.text.as_str();
            i += 1;
            if PATTERN_FIRST.contains(&name) {
                if skip_valued.contains(&t) {
                    i += 1;
                    // The value of -e/--regexp is a pattern, not a path — but a pattern that
                    // names a transcript tree is an intent to search one.
                    if let Some(a) = args.get(i) {
                        self.check_session_operand(&a.text)?;
                    }
                    continue;
                }
                if skip_valued
                    .iter()
                    .any(|s| s.starts_with("--") && t.starts_with(&format!("{s}=")))
                {
                    continue;
                }
            }
            if t.starts_with('-') && t.len() > 1 && !t.contains('=') {
                continue;
            }
            if !t.starts_with('-') && pattern_pending {
                pattern_pending = false;
                // The first positional of a pattern-first command is normally the pattern, but
                // `rg --files <path>` has no pattern and its only positional is the tree being
                // walked. Either way, a positional that names a transcript tree is an intent to
                // search one, so it is judged.
                self.check_session_operand(t)?;
                continue;
            }
            if inert {
                // An existence/listing command reveals no secret, so it is allowed to name any
                // path. A transcript tree is different: listing it is the same manual read the
                // session floor refuses, so it is judged even when the command is inert.
                if let Expanded::Values(vs) = self.expand(a) {
                    for v in vs {
                        self.check_session_operand(&v)?;
                    }
                }
                continue;
            }
            match self.expand(a) {
                Expanded::Dynamic => {
                    if reader {
                        return self.deny("dynamic-operand", format!("`{name}` was handed an operand that cannot be resolved (command substitution or unknown variable), so it could be a secret."));
                    }
                }
                Expanded::Values(vs) => {
                    for v in vs {
                        if self.exists_anywhere(&v) || v.contains('/') {
                            positional_paths += 1;
                        }
                        self.check_operand(&v, reader, recursive)?;
                    }
                }
            }
        }
        // `rg foo` / `grep -r foo` with no operand searches the working directory
        if recursive && reader && positional_paths == 0 {
            for cwd in self.cwds.clone() {
                if self.is_home_ancestor(&cwd) {
                    return self.deny(
                        "recursive-over-home",
                        "a recursive search with no path operand would search the home directory.",
                    );
                }
            }
        }
        if INTERPRETERS.contains(&name) {
            for a in args {
                if let Some(n) = needle_in(&a.text) {
                    return self.deny(
                        "secret-path",
                        format!("an interpreter was handed text naming a secret location (`{n}`)."),
                    );
                }
                if let Some(family) = session_io::needle_in(&a.text) {
                    return Err(Refusal::session_transcript(
                        "session-transcript",
                        format!(
                            "an interpreter was handed text naming the {family} session transcript tree. {}",
                            session_io::alternative(family)
                        ),
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Commands whose *purpose* is to print a credential, with no secret path in their operands.
fn secret_command(name: &str, a: &[&str]) -> Option<&'static str> {
    let has = |s: &str| a.iter().any(|x| *x == s);
    let sub = |i: usize, s: &str| a.get(i).map_or(false, |x| *x == s);
    match name {
        "gh" if sub(0, "auth") && (sub(1, "token") || has("--show-token") || has("-t")) => {
            Some("prints the GitHub token")
        }
        "git" if sub(0, "credential") => Some("reads the credential helper"),
        "aws"
            if sub(0, "configure")
                && (sub(1, "export-credentials")
                    || a.iter()
                        .any(|x| x.contains("secret") || x.contains("session_token"))) =>
        {
            Some("prints AWS credentials")
        }
        "kubectl"
            if (sub(0, "config") && sub(1, "view") && has("--raw"))
                || sub(1, "secret")
                || sub(1, "secrets") =>
        {
            Some("prints cluster credentials")
        }
        "pass" | "gopass" if sub(0, "show") || a.is_empty() => Some("prints a stored password"),
        "secret-tool" if sub(0, "lookup") => Some("prints a keyring secret"),
        "gpg" | "gpg2"
            if a.iter().any(|x| {
                x.starts_with("--export-secret") || *x == "-K" || *x == "--list-secret-keys"
            }) =>
        {
            Some("exports secret keys")
        }
        "docker" if sub(0, "config") || (sub(0, "context") && has("--show-secrets")) => {
            Some("prints registry credentials")
        }
        "vault" if sub(0, "read") || sub(0, "kv") => Some("reads a vault secret"),
        "op" if sub(0, "read") || sub(0, "item") => Some("reads a 1Password secret"),
        _ => None,
    }
}

fn needle_in(text: &str) -> Option<&'static str> {
    let t = text.to_ascii_lowercase();
    for n in NEEDLES {
        if t.contains(n) {
            return Some(n);
        }
    }
    for (stem, name) in [(".env", ".env"), (".key", ".key")] {
        let mut from = 0;
        while let Some(pos) = t[from..].find(stem) {
            let end = from + pos + stem.len();
            if t[end..]
                .chars()
                .next()
                .map_or(true, |c| !c.is_ascii_alphabetic())
            {
                return Some(if name == ".env" { ".env" } else { ".key" });
            }
            from = end;
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

fn field<'a>(input: &'a Value, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|n| input.get(*n).and_then(Value::as_str))
}

/// Judge one tool call. `tool` is the Claude Code or Pi tool name (any case); `input` its arguments;
/// `cwd` where it runs; `home` the user's home. `Ok` = not a secret read; `Err` = refuse.
pub fn check(tool: &str, input: &Value, cwd: &Path, home: &Path) -> R {
    let mut a = Analyzer {
        home: home.to_path_buf(),
        cwds: vec![lexical(cwd)],
        cwd_unknown: false,
        vars: HashMap::new(),
        budget: 20_000,
    };
    match tool.to_ascii_lowercase().as_str() {
        "bash" | "monitor" => {
            let Some(cmd) = field(input, &["command", "cmd"]) else {
                return Err(Refusal::new(
                    "unparseable",
                    "a Bash call with no command; refused fail-closed.",
                ));
            };
            a.analyze(cmd, 0)
        }
        "read" | "notebookread" => {
            let Some(p) = field(input, &["file_path", "path", "notebook_path"]) else {
                return Err(Refusal::new(
                    "unparseable",
                    "a Read call with no path; refused fail-closed.",
                ));
            };
            a.check_operand(p, true, false)
        }
        "grep" => {
            let path = field(input, &["path"]).unwrap_or(".");
            a.check_operand(path, true, true)?;
            if let Some(g) = field(input, &["glob", "include"]) {
                if !g.starts_with('!') {
                    let leaf = Path::new(g.trim_start_matches("**/"));
                    if let Some(what) = classify(leaf) {
                        return Err(Refusal::new(
                            "secret-path",
                            format!("the glob `{g}` selects {what}."),
                        ));
                    }
                }
            }
            if input.get("path").is_none() && a.is_home_ancestor(&lexical(cwd)) {
                return Err(Refusal::new(
                    "recursive-over-home",
                    "a search with no path would cover the home directory.",
                ));
            }
            Ok(())
        }
        // `glob`/`find`/`ls` return names, which reveal no content: the same as `ls` — except for a
        // session transcript tree, where listing the tree is the same manual read the session floor
        // refuses, and where the tool has no other way to reach the session.
        "glob" => {
            if let Some(p) = field(input, &["path", "cwd"]) {
                a.check_session_operand(p)?;
            }
            if let Some(pat) = field(input, &["pattern"]) {
                if pat.starts_with('/') || pat.starts_with('~') {
                    a.check_session_operand(pat)?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bash(cmd: &str) -> R {
        let home = Path::new("/home/u");
        check(
            "Bash",
            &json!({"command": cmd}),
            Path::new("/home/u/work/repo"),
            home,
        )
    }

    #[test]
    fn classification_is_component_based() {
        for ok in [
            "/r/.gitignore",
            "/r/.github/x.yml",
            "/r/CLAUDE.md",
            "/r/.keyboard",
            "/r/.env.example",
            "/h/.ssh/id_ed25519.pub",
            "/r/src/lib.rs",
        ] {
            assert_eq!(classify(Path::new(ok)), None, "{ok}");
        }
        for bad in [
            "/r/.env",
            "/r/.env.local",
            "/h/.ssh/known_hosts",
            "/r/a.pem",
            "/r/x/id_rsa",
            "/h/.aws/config",
            "/h/.config/gh/hosts.yml",
            "/proc/self/environ",
            "/r/secrets/a.txt",
            "/h/.docker/config.json",
        ] {
            assert!(classify(Path::new(bad)).is_some(), "{bad}");
        }
    }

    #[test]
    fn the_simple_shapes() {
        assert!(bash("cat .env").is_err());
        assert!(bash("\\cat .env").is_err());
        assert!(bash("ca''t .env").is_err());
        assert!(bash("echo ok | tee ~/.ssh/x").is_err());
        assert!(bash("grep -n '.env' src/x.rs").is_ok());
        assert!(bash("ls ~/.ssh").is_ok());
        assert!(bash("test -e .env && echo yes").is_ok());
    }

    #[test]
    fn unparseable_fails_closed() {
        assert_eq!(bash("echo 'unterminated").unwrap_err().rule, "unparseable");
        assert_eq!(bash("echo $(cat").unwrap_err().rule, "unparseable");
    }
}
