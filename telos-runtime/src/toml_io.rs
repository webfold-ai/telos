//! The account file's syntax: a strict subset of TOML, in and out.
//!
//! One `[budget]` table and `[[reservation]]` tables, with `bool` / `int` /
//! basic-string values — the same subset `fleet.rs` reads, and for the same
//! reason: a document this half cannot fully understand is refused rather than
//! half-read, and the mode layer takes no dependency edge for a file only this
//! module reads.
//!
//! Every reader refusal names the 1-based line the reader saw, so
//! "unknown key `oops`" is actionable rather than merely true. `line` is 0 only
//! when a key is absent, which is a whole-document problem and not a line's.
//!
//! This file is a submodule of `budget.rs` and is not reachable on its own; the
//! accounting types it names live there.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use super::{
    check_absolute, file_name, Account, Disposition, Header, MicroUsd, RateCard, Refusal,
    ReleaseReason, Reservation, Role,
};

impl Account {
    /// Read the account file. The path MUST be absolute; the parent directory is
    /// not created, because a supervisor that invents an account directory
    /// would report an empty account as an empty world.
    ///
    /// Cost: O(bytes) in one pass, O(rows) records. The file is small by
    /// construction (one table per reservation), so the population is held in
    /// memory; every mutation is O(rows) plus O(bytes) written.
    pub fn load(path: &Path) -> Result<Self, Refusal> {
        check_absolute(path)?;
        let text = fs::read_to_string(path).map_err(|source| Refusal::Io {
            path: path.to_path_buf(),
            source_kind: source.kind().to_string(),
        })?;
        Self::parse(&text, path)
    }

    /// Parse account text under `path`. Public so a control can feed a doctored
    /// document through the identical parser without touching a filesystem.
    pub fn parse(text: &str, path: &Path) -> Result<Self, Refusal> {
        check_absolute(path)?;
        let (header, rows) = split(text, path)?;
        Ok(Self {
            path: path.to_path_buf(),
            header: read_header(&header, path)?,
            rows: read_rows(rows, path)?,
        })
    }

    /// Write the account file atomically: temp file in the same directory, then
    /// `rename`, then an `fsync` of the directory so the new name itself is
    /// durable. A reader that opens the path sees either the previous bytes or
    /// these.
    ///
    /// Cost: O(bytes) written, 2 `fsync` calls, no partial state in between.
    pub fn save(&self) -> Result<(), Refusal> {
        check_absolute(&self.path)?;
        let text = self.to_toml();
        let directory = self.path.parent().ok_or_else(|| Refusal::Io {
            path: self.path.clone(),
            source_kind: "InvalidInput".to_string(),
        })?;
        let mut temp = None;
        for attempt in 0..8u32 {
            let candidate = directory.join(format!(
                "{}.tmp.{}.{attempt}",
                file_name(&self.path),
                std::process::id()
            ));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    temp = Some((candidate, file));
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(Refusal::Io {
                        path: candidate,
                        source_kind: error.kind().to_string(),
                    })
                }
            }
        }
        let (temp_path, mut file) = temp.ok_or_else(|| Refusal::Io {
            path: self.path.clone(),
            source_kind: "AlreadyExists".to_string(),
        })?;
        let written = file
            .write_all(text.as_bytes())
            .and_then(|()| file.sync_all());
        drop(file);
        let renamed = match written {
            Ok(()) => fs::rename(&temp_path, &self.path).map_err(|error| Refusal::Io {
                path: self.path.clone(),
                source_kind: error.kind().to_string(),
            }),
            Err(error) => Err(Refusal::Io {
                path: temp_path.clone(),
                source_kind: error.kind().to_string(),
            }),
        };
        if let Err(refusal) = renamed {
            // A temp file left behind is a state file a later open might read.
            let _ = fs::remove_file(&temp_path);
            return Err(refusal);
        }
        if let Ok(handle) = fs::File::open(directory) {
            let _ = handle.sync_all();
        }
        Ok(())
    }

    /// The canonical rendering: fixed key order, one space around `=`, double
    /// quotes, integers in decimal. Reading back [`parse`](Self::parse) output
    /// and re-rendering gives the same bytes, so a receipt of the account file
    /// is comparable.
    pub fn to_toml(&self) -> String {
        let h = &self.header;
        let mut out = String::new();
        out.push_str("[budget]\n");
        out.push_str(&format!("account = {}\n", quoted(&h.account)));
        out.push_str(&format!("role = {}\n", quoted(h.role.as_str())));
        out.push_str(&format!("authority = {}\n", quoted(&h.authority)));
        out.push_str(&format!("monthly_limit = {}\n", h.monthly_limit));
        out.push_str(&format!("protected_reserve = {}\n", h.protected_reserve));
        out.push_str(&format!("settled = {}\n", h.settled));
        out.push_str(&card_keys(h.price));
        for row in &self.rows {
            out.push_str("\n[[reservation]]\n");
            out.push_str(&format!("id = {}\n", quoted(&row.id)));
            out.push_str(&format!("task = {}\n", quoted(&row.task)));
            out.push_str(&format!("allowance = {}\n", row.allowance));
            out.push_str(&format!("held = {}\n", row.held));
            out.push_str(&format!("allocated = {}\n", row.allocated));
            out.push_str(&format!("settled = {}\n", row.settled));
            out.push_str(&format!(
                "disposition = {}\n",
                quoted(row.disposition.as_str())
            ));
            out.push_str(&format!("reason = {}\n", quoted(row.reason.as_str())));
            out.push_str(&card_keys(row.price));
        }
        out
    }
}

/// The price keys of a card. `price = "unknown"` is written for `None` so the
/// absence is a stated fact in the file rather than a missing pair of keys.
pub(super) fn card_keys(price: Option<RateCard>) -> String {
    let card = price.unwrap_or(RateCard {
        per_request: MicroUsd::ZERO,
        per_ktok_in: MicroUsd::ZERO,
        per_ktok_out: MicroUsd::ZERO,
    });
    format!(
        "price = {}\nper_request = {}\nper_ktok_in = {}\nper_ktok_out = {}\n",
        quoted(if price.is_some() { "known" } else { "unknown" }),
        card.per_request,
        card.per_ktok_in,
        card.per_ktok_out
    )
}

pub(super) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// A parsed value of the accepted subset. Integers are `i64` and narrowed by
/// the readers, so a negative figure is a refusal rather than a wrapped `u64`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Value {
    Bool(bool),
    Int(i64),
    Str(String),
}

/// A key bound to its value AND the 1-based line it was read from, so a
/// table-level refusal — an unknown key, a missing figure, a figure outside the
/// closed set — names the line the reader saw rather than line 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    line: usize,
    value: Value,
}

pub(super) type Table = BTreeMap<String, Entry>;

/// Split the document into its `[budget]` table and its `[[reservation]]`
/// tables, refusing anything outside the subset. The first error wins and names
/// its line; nothing is inferred from a document this module cannot fully read.
pub(super) fn split(text: &str, path: &Path) -> Result<(Table, Vec<Table>), Refusal> {
    let mut budget: Option<Table> = None;
    let mut rows: Vec<Table> = Vec::new();
    let mut current: Option<(usize, Table)> = None;
    let mut seen_budget_header = false;
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("[[") {
            let name = rest.strip_suffix("]]").ok_or_else(|| Refusal::Parse {
                path: path.to_path_buf(),
                line,
                problem: format!("unterminated array-of-tables header `{trimmed}`"),
            })?;
            if name != "reservation" {
                return Err(Refusal::Parse {
                    path: path.to_path_buf(),
                    line,
                    problem: format!("unknown section `[[{name}]]`"),
                });
            }
            if let Some((_, finished)) = current.take() {
                rows.push(finished);
            }
            current = Some((line, Table::new()));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('[') {
            let name = rest.strip_suffix(']').ok_or_else(|| Refusal::Parse {
                path: path.to_path_buf(),
                line,
                problem: format!("unterminated section header `{trimmed}`"),
            })?;
            if name != "budget" {
                return Err(Refusal::Parse {
                    path: path.to_path_buf(),
                    line,
                    problem: format!("unknown section `[{name}]`"),
                });
            }
            if seen_budget_header {
                return Err(Refusal::Parse {
                    path: path.to_path_buf(),
                    line,
                    problem: "duplicate `[budget]` section".to_string(),
                });
            }
            seen_budget_header = true;
            budget = Some(Table::new());
            continue;
        }
        let (key, value) = split_pair(trimmed, path, line)?;
        let table = if let Some((_, table)) = current.as_mut() {
            table
        } else {
            match budget.as_mut() {
                Some(table) => table,
                None => {
                    return Err(Refusal::Parse {
                        path: path.to_path_buf(),
                        line,
                        problem: format!("key `{key}` before any section header"),
                    })
                }
            }
        };
        if table
            .insert(key.to_string(), Entry { line, value })
            .is_some()
        {
            return Err(Refusal::Parse {
                path: path.to_path_buf(),
                line,
                problem: format!("duplicate key `{key}`"),
            });
        }
    }
    if let Some((_, finished)) = current.take() {
        rows.push(finished);
    }
    let budget = budget.ok_or_else(|| Refusal::Parse {
        path: path.to_path_buf(),
        line: 1,
        problem: "no `[budget]` section".to_string(),
    })?;
    Ok((budget, rows))
}

fn split_pair<'a>(line: &'a str, path: &Path, at: usize) -> Result<(&'a str, Value), Refusal> {
    let bad = |problem: String| Refusal::Parse {
        path: path.to_path_buf(),
        line: at,
        problem,
    };
    let Some(eq) = line.find('=') else {
        return Err(bad(format!("`{line}` is not `key = value`")));
    };
    let key = line[..eq].trim();
    let rest = line[eq + 1..].trim();
    if key.is_empty() {
        return Err(bad(format!("`{line}` has an empty key")));
    }
    if !key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(bad(format!("key `{key}` is outside the accepted subset")));
    }
    let value = parse_value(rest).map_err(bad)?;
    Ok((key, value))
}

fn parse_value(text: &str) -> Result<Value, String> {
    if text == "true" {
        return Ok(Value::Bool(true));
    }
    if text == "false" {
        return Ok(Value::Bool(false));
    }
    if let Some(body) = text.strip_prefix('"') {
        let (value, rest) = basic_string(body)?;
        if rest.trim().is_empty() {
            return Ok(Value::Str(value));
        }
    }
    if let Ok(digits) = text.parse::<i64>() {
        return Ok(Value::Int(digits));
    }
    Err(format!("`{text}` is not a bool, an int or a basic string"))
}

fn basic_string(text: &str) -> Result<(String, &str), String> {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        match character {
            '"' => return Ok((out, chars.as_str())),
            '\\' => match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some(other) => return Err(format!("`\\{other}` is not an accepted escape")),
                None => return Err("a trailing backslash".to_string()),
            },
            other => out.push(other),
        }
    }
    Err("an unterminated basic string".to_string())
}

pub(super) fn read_header(table: &Table, path: &Path) -> Result<Header, Refusal> {
    let bad = |problem: String| Refusal::Parse {
        path: path.to_path_buf(),
        line: 0,
        problem,
    };
    // A reader refusal already carries its line; this only adds the path.
    let pathed = |error: LineProblem| Refusal::Parse {
        path: path.to_path_buf(),
        line: error.line,
        problem: error.problem,
    };
    reject_unknown(
        table,
        &[
            "account",
            "role",
            "authority",
            "monthly_limit",
            "protected_reserve",
            "settled",
            "price",
            "per_request",
            "per_ktok_in",
            "per_ktok_out",
        ],
    )
    .map_err(pathed)?;
    let role_text = string_of(table, "role").map_err(pathed)?;
    let role = Role::from_str(role_text).ok_or_else(|| {
        bad(format!(
            "`role = \"{role_text}\"` is not `authority` or `instance`"
        ))
    })?;
    Ok(Header {
        account: string_of(table, "account").map_err(pathed)?.to_string(),
        role,
        authority: string_of(table, "authority").map_err(pathed)?.to_string(),
        monthly_limit: usd_of(table, "monthly_limit").map_err(pathed)?,
        protected_reserve: usd_of(table, "protected_reserve").map_err(pathed)?,
        settled: usd_of(table, "settled").map_err(pathed)?,
        price: price_of(table).map_err(pathed)?,
    })
}

pub(super) fn read_rows(tables: Vec<Table>, path: &Path) -> Result<Vec<Reservation>, Refusal> {
    let mut rows = Vec::with_capacity(tables.len());
    for table in tables {
        let pathed = |error: LineProblem| Refusal::Parse {
            path: path.to_path_buf(),
            line: error.line,
            problem: error.problem,
        };
        reject_unknown(
            &table,
            &[
                "id",
                "task",
                "allowance",
                "held",
                "allocated",
                "settled",
                "disposition",
                "reason",
                "price",
                "per_request",
                "per_ktok_in",
                "per_ktok_out",
            ],
        )
        .map_err(pathed)?;
        let disposition_text = string_of(&table, "disposition").map_err(pathed)?;
        let disposition = Disposition::from_str(disposition_text).ok_or_else(|| {
            pathed(LineProblem::at(
                line_of(&table, "disposition"),
                format!("`disposition = \"{disposition_text}\"` is not in the closed set"),
            ))
        })?;
        let reason_text = string_of(&table, "reason").map_err(pathed)?;
        let reason = ReleaseReason::from_str(reason_text).ok_or_else(|| {
            pathed(LineProblem::at(
                line_of(&table, "reason"),
                format!("`reason = \"{reason_text}\"` is not in the closed set"),
            ))
        })?;
        rows.push(Reservation {
            id: string_of(&table, "id").map_err(pathed)?.to_string(),
            task: string_of(&table, "task").map_err(pathed)?.to_string(),
            allowance: usd_of(&table, "allowance").map_err(pathed)?,
            held: usd_of(&table, "held").map_err(pathed)?,
            allocated: usd_of(&table, "allocated").map_err(pathed)?,
            settled: usd_of(&table, "settled").map_err(pathed)?,
            disposition,
            reason,
            price: price_of(&table).map_err(pathed)?,
        });
    }
    Ok(rows)
}

/// A reader refusal with the 1-based line the reader saw. `line` is 0 only when
/// the key is absent, which is a whole-document problem rather than a line's.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LineProblem {
    line: usize,
    problem: String,
}

impl LineProblem {
    fn at(line: usize, problem: String) -> Self {
        Self { line, problem }
    }
}

fn line_of(table: &Table, key: &str) -> usize {
    table.get(key).map_or(0, |entry| entry.line)
}

fn reject_unknown(table: &Table, accepted: &[&str]) -> Result<(), LineProblem> {
    for (key, entry) in table {
        if !accepted.contains(&key.as_str()) {
            return Err(LineProblem::at(entry.line, format!("unknown key `{key}`")));
        }
    }
    Ok(())
}

fn string_of<'a>(table: &'a Table, key: &str) -> Result<&'a str, LineProblem> {
    match table.get(key) {
        Some(Entry {
            value: Value::Str(text),
            ..
        }) => Ok(text.as_str()),
        Some(Entry { line, .. }) => Err(LineProblem::at(
            *line,
            format!("`{key}` is not a basic string"),
        )),
        None => Err(LineProblem::at(0, format!("`{key}` is missing"))),
    }
}

fn usd_of(table: &Table, key: &str) -> Result<MicroUsd, LineProblem> {
    match table.get(key) {
        Some(Entry {
            line,
            value: Value::Int(digits),
        }) => u64::try_from(*digits)
            .map(MicroUsd::new)
            .map_err(|_| LineProblem::at(*line, format!("`{key}` is negative: {digits}"))),
        Some(Entry { line, .. }) => Err(LineProblem::at(*line, format!("`{key}` is not an int"))),
        None => Err(LineProblem::at(0, format!("`{key}` is missing"))),
    }
}

fn price_of(table: &Table) -> Result<Option<RateCard>, LineProblem> {
    match string_of(table, "price")? {
        "unknown" => Ok(None),
        "known" => Ok(Some(RateCard {
            per_request: usd_of(table, "per_request")?,
            per_ktok_in: usd_of(table, "per_ktok_in")?,
            per_ktok_out: usd_of(table, "per_ktok_out")?,
        })),
        other => Err(LineProblem::at(
            line_of(table, "price"),
            format!("`price = \"{other}\"` is not `known` or `unknown`"),
        )),
    }
}
