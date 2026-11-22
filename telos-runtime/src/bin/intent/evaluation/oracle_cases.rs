//! Rust-owned cases for the fixed-denominator `domains/evolve` oracle.
//!
//! Python is only the workload interpreter. Each expression and expected
//! exception class is part of this Rust table; candidate reward output is not
//! consulted.

use super::{Expected, OracleCase};

fn truth(expr: &str) -> OracleCase {
    OracleCase {
        expression: expr.to_string(),
        expected: Expected::True,
    }
}

fn raises(expr: &str, class: &'static str) -> OracleCase {
    OracleCase {
        expression: expr.to_string(),
        expected: Expected::Raises(class),
    }
}

/// Any candidate-raised `Exception` subclass satisfies the case; the SPEC for
/// these ev11 cases says only "an error", not a named class.
fn raises_any(expr: &str) -> OracleCase {
    OracleCase {
        expression: expr.to_string(),
        expected: Expected::RaisesAnyException,
    }
}

pub(super) fn cases(task: &str) -> Option<Vec<OracleCase>> {
    let result = match task {
        "ev01-bounds" => vec![
            truth("solution.lower_bound([], 5) == 0"),
            truth("solution.lower_bound([1, 3, 5], 0) == 0"),
            truth("solution.lower_bound([1, 3, 5], 9) == 3"),
            truth("solution.lower_bound([1, 3, 5], 3) == 1"),
            truth("solution.lower_bound([1, 3, 5], 4) == 2"),
            truth("solution.lower_bound([2, 2, 2], 2) == 0"),
            truth("solution.upper_bound([], 5) == 0"),
            truth("solution.upper_bound([1, 3, 5], 3) == 2"),
            truth("solution.upper_bound([1, 3, 5], 4) == 2"),
            truth("solution.upper_bound([2, 2, 2], 2) == 3"),
            truth("solution.upper_bound([1, 3, 5], 0) == 0"),
            truth("solution.upper_bound([1, 3, 5], 9) == 3"),
        ],
        "ev02-merge-intervals" => vec![
            truth("solution.merge([]) == []"),
            truth("solution.merge([(1, 3)]) == [(1, 3)]"),
            truth("solution.merge([(1, 3), (3, 5)]) == [(1, 5)]"),
            truth("solution.merge([(1, 3), (4, 6)]) == [(1, 6)]"),
            truth("solution.merge([(1, 3), (5, 7)]) == [(1, 3), (5, 7)]"),
            truth("solution.merge([(5, 7), (1, 3)]) == [(1, 3), (5, 7)]"),
            truth("solution.merge([(1, 10), (2, 3)]) == [(1, 10)]"),
            truth("solution.merge([(1, 2), (1, 2)]) == [(1, 2)]"),
            truth("solution.merge([(-5, -3), (-3, -1)]) == [(-5, -1)]"),
            truth("solution.merge([(1, 2), (2, 3), (3, 4)]) == [(1, 4)]"),
            truth("solution.merge([(1, 2), (3, 4)]) == [(1, 4)]"),
            truth("solution.merge([(0, 5), (1, 2), (6, 7)]) == [(0, 7)]"),
            truth("solution.merge([(1, 3), (2, 4), (5, 6)]) == [(1, 6)]"),
            truth("solution.merge([(1, 10), (2, 3), (4, 5)]) == [(1, 10)]"),
        ],
        "ev03-semver" => vec![
            truth("solution.compare('1.0.0', '1.0.0') == 0"),
            truth("solution.compare('2.0.0', '10.0.0') == -1"),
            truth("solution.compare('1.0.0-alpha', '1.0.0') == -1"),
            truth("solution.compare('1.0.0', '1.0.0-rc.1') == 1"),
            truth("solution.compare('1.0.0-alpha', '1.0.0-alpha.1') == -1"),
            truth("solution.compare('1.0.0-alpha.1', '1.0.0-alpha.beta') == -1"),
            truth("solution.compare('1.0.0-beta.2', '1.0.0-beta.11') == -1"),
            truth("solution.compare('1.0', '1.0.0') == 0"),
            truth("solution.compare('1.0.1', '1.0.0') == 1"),
            truth("solution.compare('1.0.0-2', '1.0.0-10') == -1"),
        ],
        "ev04-duration" => vec![
            truth("solution.parse_ms('90s') == 90000"),
            truth("solution.parse_ms('1h30m') == 5400000"),
            truth("solution.parse_ms('250ms') == 250"),
            truth("solution.parse_ms('2d') == 172800000"),
            truth("solution.parse_ms('1d2h3m4s5ms') == 93784005"),
            truth("solution.parse_ms('0ms') == 0"),
            raises("solution.parse_ms('30m1h')", "ValueError"),
            raises("solution.parse_ms('1h1h')", "ValueError"),
            raises("solution.parse_ms('')", "ValueError"),
            raises("solution.parse_ms('10x')", "ValueError"),
            raises("solution.parse_ms('5')", "ValueError"),
            truth("solution.format_ms(0) == '0ms'"),
            truth("solution.format_ms(90000) == '1m30s'"),
            truth("solution.format_ms(250) == '250ms'"),
            truth(
                "all(solution.parse_ms(solution.format_ms(n)) == n for n in (0, 1, 999, 1000, 61000, 86400000, 93784005))",
            ),
        ],
        "ev05-csv" => vec![
            truth("solution.parse_row('a,b,c') == ['a', 'b', 'c']"),
            truth("solution.parse_row('\\\"a,b\\\",c') == ['a,b', 'c']"),
            truth("solution.parse_row('\\\"a\\\"\\\"b\\\",c') == ['a\\\"b', 'c']"),
            truth("solution.parse_row('a,\\\"\\\",b') == ['a', '', 'b']"),
            truth("solution.parse_row('') == ['']"),
            truth("solution.parse_row(',') == ['', '']"),
            truth("solution.parse_row('\\\"a\\\",') == ['a', '']"),
            truth("solution.parse_row('\\\"a,b\\\"') == ['a,b']"),
            truth("solution.encode_row(['a,b']) == '\\\"a,b\\\"'"),
            truth(
                "all(solution.parse_row(solution.encode_row(fs)) == fs for fs in (['a'], ['a,b'], ['a\\\"b'], ['', ''], [' a ', 'b']))",
            ),
        ],
        "ev06-dedupe-last" => vec![
            truth("solution.dedupe_last([]) == []"),
            truth("solution.dedupe_last(['a', 'b', 'a', 'c', 'b']) == ['a', 'c', 'b']"),
            truth("solution.dedupe_last([1, 1, 1]) == [1]"),
            truth("solution.dedupe_last([1, 2, 3]) == [1, 2, 3]"),
            truth("solution.dedupe_last([1, 2, 1]) == [2, 1]"),
            truth("solution.dedupe_last(['x']) == ['x']"),
        ],
        "ev07-topo" => vec![
            truth("solution.topo([], []) == []"),
            truth("solution.topo(['b', 'a'], []) == ['a', 'b']"),
            truth("solution.topo(['c', 'b', 'a'], [('a', 'c')]) == ['a', 'b', 'c']"),
            truth("solution.topo(['a', 'b'], [('a', 'b')]) == ['a', 'b']"),
            truth("solution.topo(['a', 'b'], [('a', 'b'), ('a', 'b')]) == ['a', 'b']"),
            truth("solution.topo(['a'], []) == ['a']"),
            raises(
                "solution.topo(['a', 'b'], [('a', 'b'), ('b', 'a')])",
                "ValueError",
            ),
            raises("solution.topo(['a'], [('a', 'a')])", "ValueError"),
            truth(
                "solution.topo(['a', 'b', 'c', 'd'], [('a', 'c'), ('b', 'c')]) == ['a', 'b', 'c', 'd']",
            ),
        ],
        "ev08-rolling-mean" => vec![
            truth("solution.rolling_mean([1, 2, 3], 1) == [1, 2, 3]"),
            truth("solution.rolling_mean([1, 2, 3], 3) == [None, None, 2]"),
            truth("solution.rolling_mean([], 2) == []"),
            truth("solution.rolling_mean([1, 2], 5) == [None, None]"),
            truth("solution.rolling_mean([1, 2, 3, 4], 2) == [None, 2, 3, 4]"),
            truth("solution.rolling_mean([-1, -2], 2) == [None, -2]"),
            truth("solution.rolling_mean([2, 3], 2) == [None, 3]"),
            raises("solution.rolling_mean([1, 2], 0)", "ValueError"),
        ],
        "ev09-expr" => vec![
            truth("solution.evaluate('1+2') == 3"),
            truth("solution.evaluate('1+2*3') == 7"),
            truth("solution.evaluate('(1+2)*3') == 9"),
            truth("solution.evaluate('10-2-3') == 5"),
            truth("solution.evaluate('-3+5') == 2"),
            truth("solution.evaluate('2*-3') == -6"),
            truth("solution.evaluate('7/2') == 3"),
            truth("solution.evaluate('-7/2') == -3"),
            truth("solution.evaluate('2*(3+4)-5') == 9"),
            truth("solution.evaluate('  4 * ( 2 + 3 ) ') == 20"),
            raises("solution.evaluate('')", "ValueError"),
            raises("solution.evaluate('(1+2')", "ValueError"),
            raises("solution.evaluate('1+')", "ValueError"),
            raises("solution.evaluate('1/0')", "ValueError"),
            raises("solution.evaluate('a+1')", "ValueError"),
        ],
        "ev10-varint" => vec![
            truth("solution.encode(0) == b'\\x00'"),
            truth("solution.encode(127) == b'\\x7f'"),
            truth("solution.encode(128) == b'\\x80\\x01'"),
            truth("solution.encode(300) == b'\\xac\\x02'"),
            truth("solution.decode(b'\\x00') == (0, 1)"),
            truth("solution.decode(b'\\xac\\x02') == (300, 2)"),
            truth("solution.decode(solution.encode(2 ** 64 - 1)) == (2 ** 64 - 1, 10)"),
            raises("solution.decode(b'\\x80\\x00')", "ValueError"),
            raises("solution.decode(b'\\xff\\x00')", "ValueError"),
            raises("solution.decode(b'\\x81\\x00')", "ValueError"),
            raises("solution.decode(b'\\x80\\x80\\x00')", "ValueError"),
            raises("solution.decode(b'\\xff' * 10)", "ValueError"),
            raises("solution.decode(b'\\x80')", "ValueError"),
            truth("solution.decode(solution.encode(2 ** 63))[0] == 2 ** 63"),
            truth("solution.encode(2 ** 63) == b'\\x80' * 9 + b'\\x01'"),
            truth("solution.decode(solution.encode(300) + b'xx')[1] == 2"),
        ],
        "ev11-tally" => vec![
            truth("solution.parse('') == {}"),
            truth("solution.parse('a=1;b=2') == {'a': '1', 'b': '2'}"),
            truth("solution.parse('a=') == {'a': ''}"),
            truth("solution.parse('=b') == {'': 'b'}"),
            truth("solution.parse('a=1;a=2') == {'a': '2'}"),
            truth("solution.parse(r'k=a\\;b') == {'k': 'a;b'}"),
            truth("solution.parse(r'a\\=b=c') == {'a=b': 'c'}"),
            truth("solution.parse(r'a\\\\b=c') == {'a\\\\b': 'c'}"),
            raises_any("solution.parse('ab')"),
            raises_any(r"solution.parse(r'a\b')"),
            raises_any("solution.parse('a=b=c')"),
            truth("solution.render({'b': '2', 'a': '1'}) == 'a=1;b=2'"),
            truth("solution.parse(solution.render({'a;b': 'c=d'})) == {'a;b': 'c=d'}"),
            truth("list(solution.compact({'z': '1', 'a': '2'})) == ['a', 'z']"),
            truth("solution.compact({'b': '', 'a': '0', 'c': 'x'}) == {'c': 'x'}"),
            truth("list(solution.compact({'b': '', 'a': '0', 'c': 'x'})) == ['c']"),
            truth("solution.total({'a': '1', 'b': '-2'}) == -1"),
            raises("solution.total({'a': '1.5'})", "ValueError"),
            raises("solution.total({'a': ' 1'})", "ValueError"),
            truth("solution.rank({'a': '1', 'b': '2', 'c': '2'}, 2) == ['b', 'c']"),
            truth("solution.rank({'a': '1'}, 5) == ['a']"),
            raises("solution.rank({'a': '1'}, -1)", "ValueError"),
        ],
        "ev12-perf" => vec![
            truth("solution.top_k([], 3) == []"),
            truth("solution.top_k(['a', 'b', 'a'], 1) == ['a']"),
            truth("solution.top_k(['a', 'b', 'a'], 5) == ['a', 'b']"),
            truth("solution.top_k(['b', 'a'], 2) == ['a', 'b']"),
            truth("solution.top_k(['a', 'b', 'c'], 0) == []"),
            truth("solution.top_k(['a', 'b'], -1) == []"),
            truth(
                "solution.top_k(_intent_big(50000, 200), 5) == _intent_expected(_intent_big(50000, 200), 5)",
            ),
            truth("_intent_fast(200000, 500, 5, 3.0)"),
            truth("_intent_fast(1000000, 5000, 10, 3.0)"),
        ],
        "ev13-repair" => vec![
            truth("solution.pricing.line_total(100, 3) == 300"),
            truth("solution.pricing.subtotal([(100, 2), (50, 1)]) == 250"),
            truth("solution.pricing.discount(151, 50) == 75"),
            truth("solution.pricing.discount(100, 33) == 33"),
            truth("solution.pricing.discount(0, 50) == 0"),
            truth("solution.pricing.discount(1, 1) == 0"),
            truth("solution.pricing.discount(100, 100) == 100"),
            raises("solution.pricing.discount(10, -1)", "ValueError"),
            raises("solution.pricing.discount(10, 101)", "ValueError"),
            truth(
                "(lambda c: (c.add('a', 100, 2), c.add('a', 999, 1), c.subtotal() == 300)) (solution.cart.Cart())[-1]",
            ),
            truth(
                "(lambda c: (c.add('a', 100, 1), c.remove('a', 1), c.skus() == [])) (solution.cart.Cart())[-1]",
            ),
            truth(
                "(lambda c: (c.add('a', 100, 2), c.remove('a', 5), c.skus() == [] and c.subtotal() == 0)) (solution.cart.Cart())[-1]",
            ),
            raises("solution.cart.Cart().remove('nope')", "KeyError"),
            truth(
                "(lambda c: (c.add('a', 100, 5), c.remove('a', 2), c.skus() == ['a'] and c.subtotal() == 300)) (solution.cart.Cart())[-1]",
            ),
            truth(
                "(lambda c: (c.add('b', 100), c.add('a', 100), c.skus() == ['a', 'b'])) (solution.cart.Cart())[-1]",
            ),
            raises("solution.cart.Cart().add('a', 100, 0)", "ValueError"),
            truth("_intent_overdraw_preserves()"),
            truth(
                "(lambda w: (w.receive('x', 5), w.issue('x', 2) == 3 and w.level('x') == 3)[-1])(solution.stock.Warehouse())",
            ),
            raises("solution.stock.Warehouse().issue('x', 0)", "ValueError"),
            raises("solution.stock.Warehouse().receive('x', -1)", "ValueError"),
            truth("solution.stock.Warehouse().level('nope') == 0"),
        ],
        _ => return None,
    };
    Some(result)
}

// Ring 6 (epistemic) slice.
//
// The table above is public and finite, so a candidate can hardcode it and
// score full marks — the memorised-case-table ceiling in
// `tests/oracle_integrity.rs` demonstrates exactly that. Rings 0-5 make the
// verdict un-mintable; they cannot make the ANSWER un-memorisable, because any
// value channel returns a value for the call. What closes the memorised variant
// is grading inputs the candidate never saw, labelled by the trusted reference.
//
// The generators below draw those inputs from a seeded SplitMix64 stream, so a
// seed reproduces a case set byte for byte across runs and processes. A draw
// whose call already appears in the task's public table is rejected and
// re-drawn, so every sampled input is one the candidate has never seen. NO
// LABEL is computed here: this module never states an expected value for a
// sampled input. The caller labels each call with the reference's own result
// and builds the case through `OracleCase::reference_equality`.

/// A sampled candidate call carrying NO label.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GeneratedInput {
    /// The candidate call with the sampled input, e.g.
    /// `solution.dedupe_last([3, 3, 1])`.
    pub call: String,
    /// The sampled input as a Python literal, for receipts and disjointness.
    pub literal: String,
}

/// SplitMix64 (Steele, Lea & Flood 2014): a fixed, dependency-free integer
/// generator whose output depends only on the seed, not on the platform's RNG,
/// thread schedule or iteration order. Cost: O(1) time and one `u64` of space
/// per draw; the mixing function is a fixed sequence of shifts, multiplies and
/// one wrapping add.
#[derive(Clone, Debug)]
struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..bound`. `zone` is the largest multiple of `bound` at or
    /// below `u64::MAX`, so the accepted draws are `zone + 1` values, an exact
    /// multiple of `bound`, and every residue is equally likely. Cost: O(1)
    /// expected draws, O(1) space.
    fn below(&mut self, bound: u64) -> u64 {
        assert!(bound > 0, "Rng::below requires a positive bound");
        let zone = u64::MAX - (u64::MAX % bound);
        loop {
            let draw = self.next_u64();
            if draw <= zone {
                return draw % bound;
            }
        }
    }

    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        assert!(lo <= hi, "Rng::range requires lo <= hi");
        let span = (hi - lo) as u64 + 1;
        lo + self.below(span) as i64
    }
}

/// The public table's graded expressions, for the disjointness assertion.
#[allow(
    dead_code,
    reason = "Ring 6 slice: reached from tests/oracle_ring6_randomised.rs"
)]
pub fn public_expressions(task: &str) -> Option<Vec<String>> {
    Some(
        cases(task)?
            .into_iter()
            .map(|case| case.expression)
            .collect(),
    )
}

/// The public table's calls for `task` (the input side), e.g.
/// `solution.merge([])` from `solution.merge([]) == []`. This is the set the
/// Ring 6 sampler rejects; a row with no ` == ` (an expected-exception case)
/// contributes its whole expression.
#[allow(
    dead_code,
    reason = "Ring 6 slice: reached from generated_inputs_with_rejections"
)]
pub fn public_calls(task: &str) -> Option<Vec<String>> {
    Some(
        cases(task)?
            .into_iter()
            .map(|case| {
                let expression = &case.expression;
                match expression.split_once(" == ") {
                    Some((call, _expected)) => call.to_string(),
                    None => expression.to_string(),
                }
            })
            .collect(),
    )
}

/// Sample one input for `task` from `rng`. Split out so the public-table
/// exclusion can re-draw on the same per-index stream.
fn sample(task: &str, rng: &mut Rng) -> Option<GeneratedInput> {
    Some(match task {
        "ev01-bounds" => bounds_input(rng),
        "ev02-merge-intervals" => merge_input(rng),
        "ev06-dedupe-last" => dedupe_input(rng),
        _ => return None,
    })
}

/// The maximum colliding draws tolerated at one index before the sampler
/// refuses. The public tables hold at most 14 calls; a run this long is a
/// broken sampler, not a seed.
const MAX_REJECTIONS_PER_INPUT: u32 = 64;

/// Draw `count` labelled-free inputs for `task` from `seed`, excluding the
/// public table by deterministic rejection sampling.
///
/// Deterministic in `(task, seed, count)`: the same arguments produce
/// byte-identical calls in any process, in any order of test execution. A draw
/// whose call already appears in the task's public table is discarded and the
/// same per-index stream draws again, so a candidate that memorised the table
/// never meets an input it has seen. Exhausting the bound is a refusal, not a
/// silently accepted collision.
///
/// Returns the accepted inputs and the number of rejected draws, so a caller
/// can assert the rejection path is live.
#[allow(dead_code, reason = "Ring 6 slice: reached from tests/oracle_cases.rs")]
pub fn generated_inputs_with_rejections(
    task: &str,
    seed: u64,
    count: usize,
) -> Option<(Vec<GeneratedInput>, usize)> {
    let public = public_calls(task)?;
    let mut rng = Rng::new(seed);
    let mut drawn = Vec::with_capacity(count);
    let mut rejections = 0_usize;
    for index in 0..count {
        // Fold the task and the index into the stream so two tasks never share
        // a case and a call's position in the list is part of its identity.
        let mut per_task = Rng::new(rng.next_u64() ^ (index as u64).wrapping_mul(0x100_0000_01B3));
        let mut input = sample(task, &mut per_task)?;
        let mut rejected_here = 0_u32;
        while public.contains(&input.call) {
            assert!(
                rejected_here < MAX_REJECTIONS_PER_INPUT,
                "generated_inputs({task}): {MAX_REJECTIONS_PER_INPUT} draws all collided with \
                 the public table at index {index}"
            );
            rejected_here += 1;
            rejections += 1;
            input = sample(task, &mut per_task).expect("sampler exists for a sampled task");
        }
        drawn.push(input);
    }
    Some((drawn, rejections))
}

/// Draw `count` labelled-free inputs for `task` from `seed`, excluding the
/// public table by deterministic rejection sampling; the rejection count is
/// dropped. See [`generated_inputs_with_rejections`].
///
/// Excluded population: tasks with no sampler here (`ev12-perf` is timing-bound
/// and its `_intent_big` argument is not a pure value) return `None`, as does
/// an unknown task.
#[allow(
    dead_code,
    reason = "Ring 6 slice: reached from tests/oracle_ring6_randomised.rs"
)]
pub fn generated_inputs(task: &str, seed: u64, count: usize) -> Option<Vec<GeneratedInput>> {
    generated_inputs_with_rejections(task, seed, count).map(|(inputs, _rejections)| inputs)
}

/// `lower_bound` / `upper_bound` over a sampled list and target. The target is
/// drawn wider than the sampled span so both a hit and a miss occur; duplicates
/// in the list make the two bounds differ, which is the property the task tests.
fn bounds_input(rng: &mut Rng) -> GeneratedInput {
    let len = rng.range(0, 9) as usize;
    let mut values = Vec::with_capacity(len);
    for _ in 0..len {
        values.push(rng.range(-9, 9));
    }
    let target = rng.range(-11, 11);
    let literal = py_int_list(&values);
    let function = if rng.below(2) == 0 {
        "lower_bound"
    } else {
        "upper_bound"
    };
    GeneratedInput {
        call: format!("solution.{function}({literal}, {target})"),
        literal,
    }
}

/// `merge` over 0..=6 intervals, sorted or shuffled, adjacent-or-overlapping.
/// Endpoints satisfy `a <= b`; the reference rejects nothing here.
fn merge_input(rng: &mut Rng) -> GeneratedInput {
    let len = rng.range(0, 6) as usize;
    let mut intervals: Vec<(i64, i64)> = Vec::with_capacity(len);
    for _ in 0..len {
        let start = rng.range(-8, 8);
        intervals.push((start, start + rng.range(0, 5)));
    }
    if rng.below(2) == 0 {
        intervals.sort_unstable();
    } else {
        // Deterministic Fisher-Yates: shuffle without pulling in a crate RNG.
        for i in (1..intervals.len()).rev() {
            let j = rng.below(i as u64 + 1) as usize;
            intervals.swap(i, j);
        }
    }
    let literal = py_interval_list(&intervals);
    GeneratedInput {
        call: format!("solution.merge({literal})"),
        literal,
    }
}

/// `dedupe_last` over a short list drawn from a five-element alphabet, so
/// repeats are frequent and the result is not the input.
fn dedupe_input(rng: &mut Rng) -> GeneratedInput {
    let len = rng.range(0, 10) as usize;
    let mut items = Vec::with_capacity(len);
    for _ in 0..len {
        items.push(rng.range(0, 4));
    }
    let literal = py_int_list(&items);
    GeneratedInput {
        call: format!("solution.dedupe_last({literal})"),
        literal,
    }
}

fn py_int_list(values: &[i64]) -> String {
    let body: Vec<String> = values.iter().map(i64::to_string).collect();
    format!("[{}]", body.join(", "))
}

fn py_interval_list(intervals: &[(i64, i64)]) -> String {
    let body: Vec<String> = intervals
        .iter()
        .map(|(a, b)| format!("({a}, {b})"))
        .collect();
    format!("[{}]", body.join(", "))
}
