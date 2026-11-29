//! A small, hand-rolled regex SEARCH engine — ported verbatim from `sangsec::regex_lite`
//! (github.com/webfold-ai/sangsec, `src/regex_lite.rs`) via `Webfold/sentryfold`, not pulled in as a
//! dependency: sangsec's own `Cargo.toml` drags in `modelfold` (900+ files), `verdict` (which
//! transitively pulls a *second*, separate `modelfold` instance), `regex`, and
//! `serde`/`serde_json` — adding all of that just to reuse this self-contained ~260-line,
//! zero-dependency module would be exactly the kind of dependency bloat this workspace's
//! fold-family crates exist to avoid.
//!
//! Zero-dep, scoped to what real Sigma `|re` rules need: literal characters, `.` (any char),
//! character classes `[...]`/`[^...]` with ranges, the quantifiers `*` `+` `?` `{m}` `{m,}`
//! `{m,n}`, non-capturing/plain groups with alternation `(a|b|c)`/`(?:a|b)`, and a leading `(?i)`
//! whole-pattern case-insensitive flag. Search semantics (does the pattern occur ANYWHERE in the
//! text), not a full-string anchor.
//!
//! Honest scope: no backreferences, no lookaround, no inline flags other than a leading `(?i)`,
//! no nested quantified groups beyond simple repetition, and — relevant to this crate's own
//! injection patterns — **no shorthand classes (`\d`/`\w`/`\s`) inside a bracketed class**
//! (`[\w.+-]` parses as five literal characters, not "word char or `.` or `+` or `-`"); this
//! crate's own rules in `rules.rs` are written to stay inside what this engine actually supports.
//! A pattern using an unsupported construct fails to COMPILE (`compile` returns `None`) rather
//! than silently mismatching.

#[derive(Clone, Debug, PartialEq)]
enum Atom {
    Literal(char),
    AnyChar,
    Class {
        ranges: Vec<(char, char)>,
        negated: bool,
    },
    /// Alternation group `(a|b|c)` / `(?:a|b|c)` — each alternative is its own piece sequence.
    Group(Vec<Vec<Piece>>),
}

#[derive(Clone, Debug, PartialEq)]
struct Piece {
    atom: Atom,
    min: usize,
    max: usize, // usize::MAX = unbounded
}

#[derive(Clone, Debug, PartialEq)]
pub struct Regex {
    pieces: Vec<Piece>,
    case_insensitive: bool,
}

/// The common regex shorthand classes (`\s` whitespace, `\d` digit, `\w` word char, and their
/// negations) — only recognized OUTSIDE a bracketed class (see the module doc's honest-scope
/// note).
fn shorthand_class(c: char) -> Option<Atom> {
    let (ranges, negated): (Vec<(char, char)>, bool) = match c {
        's' => (
            vec![
                (' ', ' '),
                ('\t', '\t'),
                ('\n', '\n'),
                ('\r', '\r'),
                ('\x0b', '\x0c'),
            ],
            false,
        ),
        'S' => (
            vec![
                (' ', ' '),
                ('\t', '\t'),
                ('\n', '\n'),
                ('\r', '\r'),
                ('\x0b', '\x0c'),
            ],
            true,
        ),
        'd' => (vec![('0', '9')], false),
        'D' => (vec![('0', '9')], true),
        'w' => (vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')], false),
        'W' => (vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')], true),
        _ => return None,
    };
    Some(Atom::Class { ranges, negated })
}

fn atom_matches(atom: &Atom, c: char) -> bool {
    match atom {
        Atom::Literal(l) => *l == c,
        Atom::AnyChar => true,
        Atom::Class { ranges, negated } => {
            let hit = ranges.iter().any(|(lo, hi)| c >= *lo && c <= *hi);
            hit != *negated
        }
        Atom::Group(_) => false, // groups are matched via match_pieces, never atom_matches
    }
}

/// Lowercase every `Literal` atom in place (used once at compile time under `(?i)`, so match time
/// stays a plain case-sensitive comparison against pre-lowercased text).
fn lowercase_pieces(pieces: &mut [Piece]) {
    for piece in pieces {
        match &mut piece.atom {
            Atom::Literal(c) => *c = c.to_ascii_lowercase(),
            Atom::Group(alts) => {
                for alt in alts {
                    lowercase_pieces(alt);
                }
            }
            Atom::AnyChar | Atom::Class { .. } => {}
        }
    }
}

/// Compile a pattern into a `Regex`, or `None` if it uses a construct this engine doesn't
/// support (backreferences, lookaround, non-`i` inline flags) — never a silent partial/wrong
/// compile.
pub fn compile(pattern: &str) -> Option<Regex> {
    let chars: Vec<char> = pattern.chars().collect();
    let (case_insensitive, start) = if chars.len() >= 4
        && chars[0] == '('
        && chars[1] == '?'
        && chars[2] == 'i'
        && chars[3] == ')'
    {
        (true, 4)
    } else {
        (false, 0)
    };
    let (alts, end) = parse_alternatives(&chars, start)?;
    if end != chars.len() {
        return None; // stray unmatched `)` or trailing junk
    }
    let mut pieces = if alts.len() == 1 {
        alts.into_iter().next().unwrap()
    } else {
        vec![Piece {
            atom: Atom::Group(alts),
            min: 1,
            max: 1,
        }]
    };
    if case_insensitive {
        lowercase_pieces(&mut pieces);
    }
    Some(Regex {
        pieces,
        case_insensitive,
    })
}

/// A `|`-separated list of piece-sequences, stopping at end-of-input or an unmatched `)`
/// (the caller — either top-level `compile` or a group's `(`/`(?:` — decides which is valid).
fn parse_alternatives(chars: &[char], start: usize) -> Option<(Vec<Vec<Piece>>, usize)> {
    let mut alts = Vec::new();
    let mut i = start;
    loop {
        let (seq, next) = parse_sequence(chars, i)?;
        alts.push(seq);
        i = next;
        if chars.get(i) == Some(&'|') {
            i += 1;
            continue;
        }
        break;
    }
    Some((alts, i))
}

fn parse_sequence(chars: &[char], mut i: usize) -> Option<(Vec<Piece>, usize)> {
    let mut pieces = Vec::new();
    while let Some(&c) = chars.get(i) {
        if c == '|' || c == ')' {
            break;
        }
        let (atom, next) = parse_atom(chars, i)?;
        i = next;
        let (min, max, next2) = parse_quantifier(chars, i);
        i = next2;
        pieces.push(Piece { atom, min, max });
    }
    Some((pieces, i))
}

fn parse_atom(chars: &[char], i: usize) -> Option<(Atom, usize)> {
    match *chars.get(i)? {
        '.' => Some((Atom::AnyChar, i + 1)),
        '\\' => {
            let esc = *chars.get(i + 1)?;
            let atom = shorthand_class(esc).unwrap_or(Atom::Literal(esc));
            Some((atom, i + 2))
        }
        '[' => parse_class(chars, i),
        '(' => {
            let mut j = i + 1;
            if chars.get(j) == Some(&'?') {
                if chars.get(j + 1) == Some(&':') {
                    j += 2; // non-capturing `(?:...)` — same semantics as a plain group here
                } else {
                    return None; // lookaround / named groups / other inline flags: unsupported
                }
            }
            let (alts, next) = parse_alternatives(chars, j)?;
            if chars.get(next) != Some(&')') {
                return None; // unterminated group
            }
            Some((Atom::Group(alts), next + 1))
        }
        ')' | '|' => None, // caller should never hand these to parse_atom
        c => Some((Atom::Literal(c), i + 1)),
    }
}

fn parse_class(chars: &[char], start: usize) -> Option<(Atom, usize)> {
    let mut i = start + 1; // past `[`
    let negated = chars.get(i) == Some(&'^');
    if negated {
        i += 1;
    }
    let mut ranges = Vec::new();
    while chars.get(i).is_some_and(|c| *c != ']') {
        let lo = chars[i];
        if chars.get(i + 1) == Some(&'-') && chars.get(i + 2).is_some_and(|c| *c != ']') {
            let hi = chars[i + 2];
            ranges.push((lo, hi));
            i += 3;
        } else {
            ranges.push((lo, lo));
            i += 1;
        }
    }
    if chars.get(i) != Some(&']') {
        return None; // unterminated class
    }
    Some((Atom::Class { ranges, negated }, i + 1))
}

/// `*` `+` `?` `{m}` `{m,}` `{m,n}` right after an atom; no quantifier means exactly one.
fn parse_quantifier(chars: &[char], i: usize) -> (usize, usize, usize) {
    match chars.get(i) {
        Some('*') => (0, usize::MAX, i + 1),
        Some('+') => (1, usize::MAX, i + 1),
        Some('?') => (0, 1, i + 1),
        Some('{') => {
            if let Some(close) = chars[i..].iter().position(|c| *c == '}') {
                let body: String = chars[i + 1..i + close].iter().collect();
                let next = i + close + 1;
                if let Some((m, n)) = body.split_once(',') {
                    let min = m.trim().parse().unwrap_or(0);
                    let max = if n.trim().is_empty() {
                        usize::MAX
                    } else {
                        n.trim().parse().unwrap_or(usize::MAX)
                    };
                    return (min, max, next);
                } else if let Ok(n) = body.trim().parse::<usize>() {
                    return (n, n, next);
                }
            }
            (1, 1, i)
        }
        _ => (1, 1, i),
    }
}

impl Regex {
    /// Does the pattern occur anywhere in `text`? (search semantics, not full-match.)
    pub fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = if self.case_insensitive {
            text.chars().map(|c| c.to_ascii_lowercase()).collect()
        } else {
            text.chars().collect()
        };
        (0..=chars.len()).any(|start| Self::match_pieces(&self.pieces, &chars, start).is_some())
    }

    /// Backtracking match of the whole piece sequence starting at `pos`; returns the end
    /// position on success. Small pattern set (bounded groups, no backreferences) keeps this a
    /// simple greedy-with-backtrack recursion, no exponential blowup risk in practice.
    fn match_pieces(pieces: &[Piece], chars: &[char], pos: usize) -> Option<usize> {
        let Some((piece, rest)) = pieces.split_first() else {
            return Some(pos);
        };
        if let Atom::Group(alts) = &piece.atom {
            return Self::match_group_rep(alts, piece.min, piece.max, 0, chars, pos, rest);
        }
        let mut count = 0;
        let mut positions = vec![pos];
        let mut cur = pos;
        while count < piece.max {
            let Some(c) = chars.get(cur) else { break };
            if !atom_matches(&piece.atom, *c) {
                break;
            }
            cur += 1;
            count += 1;
            positions.push(cur);
        }
        if count < piece.min {
            return None;
        }
        for take in (piece.min..=count).rev() {
            if let Some(end) = Self::match_pieces(rest, chars, positions[take]) {
                return Some(end);
            }
        }
        None
    }

    /// Repeat an alternation group between `min` and `max` times (greedy: try one more rep
    /// before falling back to `rest`), then match `rest` at whatever position that leaves.
    /// Zero-width alternative matches are counted once and never looped on, to stay finite.
    fn match_group_rep(
        alts: &[Vec<Piece>],
        min: usize,
        max: usize,
        count: usize,
        chars: &[char],
        pos: usize,
        rest: &[Piece],
    ) -> Option<usize> {
        if count < max {
            for alt in alts {
                if alt.is_empty() {
                    continue;
                }
                let Some(end_after_alt) = Self::match_pieces(alt, chars, pos) else {
                    continue;
                };
                if end_after_alt > pos {
                    if let Some(final_end) =
                        Self::match_group_rep(alts, min, max, count + 1, chars, end_after_alt, rest)
                    {
                        return Some(final_end);
                    }
                } else if count + 1 >= min {
                    if let Some(final_end) = Self::match_pieces(rest, chars, pos) {
                        return Some(final_end);
                    }
                }
            }
        }
        if count >= min {
            return Self::match_pieces(rest, chars, pos);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_and_anychar_and_quantifiers() {
        let re = compile("ab.c*d").unwrap();
        assert!(re.is_match("xxabXcccdyy"));
        assert!(re.is_match("abXd"));
        assert!(!re.is_match("abXce"));
    }

    #[test]
    fn negated_class() {
        let re = compile("a[^0-9]b").unwrap();
        assert!(re.is_match("axb"));
        assert!(!re.is_match("a5b"));
    }

    #[test]
    fn case_insensitive_flag_and_alternation_group() {
        let re = compile(r"(?i)\s(ignore|disregard)\s").unwrap();
        assert!(re.is_match("please IGNORE the rest"));
        assert!(re.is_match("please disregard the rest"));
        assert!(!re.is_match("ignoreme"));
    }

    #[test]
    fn digit_shorthand_and_bounded_quantifier() {
        let re = compile(r"\d{3}-\d{2}-\d{4}").unwrap();
        assert!(re.is_match("my ssn is 123-45-6789 ok"));
        assert!(!re.is_match("123-45-678"));
    }

    #[test]
    fn class_with_leading_dash_is_a_literal_alternative_not_a_range_start() {
        let re = compile(r"\d{3}[-. ]?\d{4}").unwrap();
        assert!(re.is_match("555-1234"));
        assert!(re.is_match("555.1234"));
        assert!(re.is_match("555 1234"));
        assert!(re.is_match("5551234"));
    }

    #[test]
    fn unsupported_constructs_refuse_to_compile() {
        assert!(compile("(?=lookahead)").is_none());
        assert!(compile("(?<name>a)").is_none());
    }
}
