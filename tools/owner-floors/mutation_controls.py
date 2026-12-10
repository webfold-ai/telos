#!/usr/bin/env python3
"""Mutation controls for the R-P and R-M owner floors.

Each mutation is an exact source edit to telos-harness/src/owner_floor.rs. The file is restored after every run, so
the table below is a measurement, not a state change. A mutation is a control only if it turns at least one row red.
"""
import re
import subprocess
import sys

SRC = "telos-harness/src/owner_floor.rs"
original = open(SRC).read()

POLICY = "telos-harness/policy/pools.toml"
policy_original = open(POLICY).read()

MUTATIONS = [
    # ---------------- R-P ----------------
    ("R-P 1  drop the CIDR test (no forbidden network at all)", "forbidden_addresses",
     "    p.0.forbidden.iter().any(|n| in_net(*ip, n.net))",
     "    p.0.forbidden[..0].iter().any(|n| in_net(*ip, n.net))"),
    ("R-P 2  drop the second forbidden network of the CIDR test", "second forbidden net",
     "    p.0.forbidden.iter().any(|n| in_net(*ip, n.net))",
     "    p.0.forbidden[..1].iter().any(|n| in_net(*ip, n.net))"),
    ("R-P 3  allow the named bridge", "named bridge",
     "    p.0.forbidden_bridges.iter().any(|b| *b == n.as_str())\n        || bridge_carries_vlan(&n, p.0.forbidden_vlan)",
     "    p.0.forbidden_bridges.iter().take(1).any(|b| *b == n.as_str())\n        || bridge_carries_vlan(&n, p.0.forbidden_vlan)"),
    ("R-P 4  allow the vmbr-shaped bridge", "vmbr-shaped bridge",
     "    p.0.forbidden_bridges.iter().any(|b| *b == n.as_str())\n        || bridge_carries_vlan(&n, p.0.forbidden_vlan)",
     "    p.0.forbidden_bridges.iter().skip(1).any(|b| *b == n.as_str())\n        || bridge_carries_vlan(&n, p.0.forbidden_vlan)"),
    ("R-P 5  drop the forbidden-VLAN bridge test", "forbidden vlan bridge",
     "    p.0.forbidden_bridges.iter().any(|b| *b == n.as_str())\n        || bridge_carries_vlan(&n, p.0.forbidden_vlan)",
     "    p.0.forbidden_bridges.iter().any(|b| *b == n.as_str())"),
    ("R-P 6  drop the tag= test", "tag",
     '    if op.tag == Some(p.0.forbidden_vlan) {\n        return Some(format!("tag={}", p.0.forbidden_vlan));\n    }\n',
     ""),
    ("R-P 7  ignore gw= (only ip= is judged)", "gw",
     'for (k, v) in [("ip", &op.ip), ("gw", &op.gw)] {',
     'for (k, v) in [("ip", &op.ip)] {'),
    ("R-P 8  invert the Webfold hostname match", "hostname",
     "p.0.guest_prefixes.iter().any(|x| n.starts_with(x))",
     "p.0.guest_prefixes.iter().all(|x| !n.starts_with(x))"),
    ("R-P 9  drop the unknown-target default refusal", "default refuse",
     "    if target == Target::Unknown && marker.is_none() {",
     "    if false && target == Target::Unknown && marker.is_none() {"),
    ("R-P 10 let the marker buy a forbidden segment", "marker",
     "    if let Some(what) = what {\n        return Some(format!(\n            \"{shape} on a forbidden segment ({what}). {remedy}.\"\n        ));\n    }",
     "    let _ = what;"),
    ("R-P 11 forget the known non-Webfold ids", "known ids",
     "Some(v) if p.0.known_non_webfold_vmids.contains(&v.as_str()) => Target::NonWebfold,",
     "Some(v) if p.0.known_non_webfold_vmids[..0].contains(&v.as_str()) => Target::NonWebfold,"),
    ("R-P 12 the deployment tree is never recognised", "deploy tree",
     '    p.split(\'/\').any(|seg| seg == "deploy")',
     '    let _ = &p;\n    false'),
    ("R-P 13 the forbidden literal is never found", "literal",
     "pub fn forbidden_literal(text: &str) -> Option<String> {\n    let lower = text.to_ascii_lowercase();",
     "pub fn forbidden_literal(text: &str) -> Option<String> {\n    if !text.is_empty() { return None; }\n    let lower = text.to_ascii_lowercase();"),
    ("R-P 14 drop the vlan58 literal", "vlan58 literal",
     "    if contains_token(&lower, &vlan_lit) {",
     "    if contains_token(&lower, &vlan_lit) && false {"),
    ("R-P 15 the allow-list permits everything", "allow-list",
     "pub fn allowed_by(entries: &[String], path: &str, text: &str) -> bool {\n    if entries.is_empty() {\n        return false;\n    }",
     "pub fn allowed_by(entries: &[String], path: &str, text: &str) -> bool {\n    let _ = (entries, path, text);\n    return true;\n    #[allow(unreachable_code)]\n    if entries.is_empty() {\n        return false;\n    }"),
    ("R-P 16 skip the write-tool path entirely", "write tool",
     "    if is_edit {\n        let path = edit_path(input);",
     "    if is_edit {\n        return None;\n        #[allow(unreachable_code)]\n        let path = edit_path(input);"),
    ("R-P 17 skip the shell write path entirely", "shell write",
     "    for cand in write_candidates(command) {",
     "    for cand in write_candidates(command).into_iter().take(0) {"),
    ("R-P 18 the marker accepts any segment name", "marker value",
     '.unwrap_or("invalid"),',
     '.unwrap_or(placement().0.segments[0].name),'),
    # ---------------- R-M ----------------
    ("R-M 1  accept a banned pool with a suffix (code + policy, unlisted relaxed)", "banned suffix",
     [('if let Some(banned) = BANNED_POOLS.iter().find(|b| op == **b || op.starts_with(&format!("{b}/"))) {', 'if let Some(banned) = BANNED_POOLS.iter().find(|b| op == **b) {'),
      ('        let Some(e) = entry else {', '        let Some(e) = entry.or_else(|| models.iter().find(|m| m.state == "allowed")) else {')],
     None,
     ('[[pool]]\nname = "kimi-coding"\nstate = "banned"\n', ''),
     ('[[pool]]\nname = "kimi"\nstate = "banned"\n', ''),
     ('[[pool]]\nname = "moonshotai"\nstate = "banned"\n', '')),
    ("R-M 2  drop the kimi-coding ban (code + policy, unlisted relaxed)", "ban",
     [('pub const BANNED_POOLS: &[&str] = &["kimi-coding", "kimi", "moonshotai"];', 'pub const BANNED_POOLS: &[&str] = &["kimi", "moonshotai"];'),
      ('        let Some(e) = entry else {', '        let Some(e) = entry.or_else(|| models.iter().find(|m| m.state == "allowed")) else {')],
     None,
     ('[[pool]]\nname = "kimi-coding"\nstate = "banned"\n', '')),
    ("R-M 3  drop the moonshotai ban (code + policy, unlisted relaxed)", "ban",
     [('pub const BANNED_POOLS: &[&str] = &["kimi-coding", "kimi", "moonshotai"];', 'pub const BANNED_POOLS: &[&str] = &["kimi-coding", "kimi"];'),
      ('        let Some(e) = entry else {', '        let Some(e) = entry.or_else(|| models.iter().find(|m| m.state == "allowed")) else {')],
     None,
     ('[[pool]]\nname = "moonshotai"\nstate = "banned"\n', '')),
    ("R-M 4  drop every ban (code + policy, unlisted relaxed)", "ban",
     [('pub const BANNED_POOLS: &[&str] = &["kimi-coding", "kimi", "moonshotai"];', 'pub const BANNED_POOLS: &[&str] = &[];'),
      ('        let Some(e) = entry else {', '        let Some(e) = entry.or_else(|| models.iter().find(|m| m.state == "allowed")) else {')],
     None,
     ('[[pool]]\nname = "kimi-coding"\nstate = "banned"\n', ''),
     ('[[pool]]\nname = "kimi"\nstate = "banned"\n', ''),
     ('[[pool]]\nname = "moonshotai"\nstate = "banned"\n', '')),
    ("R-M 5  ignore `until` (an exhausted pool never lapses)", "until",
     "                Some(until) if now < until => {",
     "                Some(until) if now < until || until > 0 => {"),
    ("R-M 6  an exhausted model is never refused", "exhausted",
     '            "exhausted" => match e.lapses_at(now) {',
     '            "exhausted" if false => match e.lapses_at(now) {'),
    ("R-M 7  -m is not read as a model", "-m",
     '        if l == "-m" {',
     '        if false && l == "-m" {'),
    ("R-M 8  --agent is not read as a model", "--agent",
     'for flag in ["--model", "--agent"] {',
     'for flag in ["--model"] {'),
    ("R-M 9  the --model=X form is not read", "--model=",
     '            let raw = if let Some(v) = l.strip_prefix(&format!("{flag}=")) {',
     '            let raw = if let Some(v) = l.strip_prefix(&format!("{flag}=")).filter(|_| false) {'),
    ("R-M 10 the configuration line is not read", "config line",
     "pub fn model_config_lines(text: &str) -> Vec<String> {\n    let mut out = Vec::new();",
     "pub fn model_config_lines(text: &str) -> Vec<String> {\n    let mut out = Vec::new();\n    return out;"),
    ("R-M 11 the case is not normalised (operand and pool)", "case",
     [('.replace("\\\\/", "/").to_ascii_lowercase();', '.replace("\\\\/", "/");'),
      ('let v: String = b[start..j].iter().collect::<String>().to_ascii_lowercase();', 'let v: String = b[start..j].iter().collect::<String>();')],
     None),
    ("R-M 12 the escaped slash is not normalised", "escaped slash",
     '.replace("\\\\/", "/").to_ascii_lowercase();',
     '.to_ascii_lowercase();'),
    ("R-M 13 the allowed models are refused instead", "allowed models",
     '            "allowed" => continue,',
     '            "allowed" => return Some(format!("the model `{op}` is refused. {POOL_REMEDY}.")),'),
    ("R-M 14 the policy file is empty", "policy",
     'pub const POOLS_POLICY: &str = include_str!("../policy/pools.toml");',
     'pub const POOLS_POLICY: &str = "";'),
    ("R-M 15 skip the model check on a write payload", "write payload",
     "        if let Some(m) = model_write_refusal(&uncommented, now) {\n            return Some(Refusal::new(\"R-M\", m));\n        }",
     "        let _ = &uncommented;"),
    ("R-M 16 an unlisted model is allowed", "unlisted default",
     '        let Some(e) = entry else {',
     '        let Some(e) = entry.or_else(|| models.iter().find(|m| m.state == "allowed")) else {'),
    ("R-M 17 the per-model entries are ignored (only the provider's pool decides)", "per-model entries",
     "        let entry = models.iter().find(|m| m.name == op).or_else(|| {",
     "        let entry = models.iter().find(|m| m.name == op).filter(|_| false).or_else(|| {"),
    ("R-M 18 --agent is read even when it is an agent name", "--agent shape",
     "                if flag == \"--model\" || looks_like_model_id(&v) {",
     "                if true {"),
    ("R-P 22 no bridge form carries the forbidden VLAN", "vlan bridge forms",
     '        .any(|t| t == v || t == format!("vlan{v}") || t == format!("vmbr{v}") || t == format!("br{v}"))',
     '        .any(|t| false)'),
    ("R-P 19 a message value is judged as a command", "message",
     "                        let is_flag = MESSAGE_FLAGS.contains(&w.as_str()) || (short_m_is_a_message && w == \"-m\");",
     "                        let is_flag = false;"),
    ("R-P 20 a comment line is judged", "comment line",
     "    t.starts_with('#') || t.starts_with(\"//\") || t.starts_with(';') || t.starts_with(\"<!--\")",
     "    let _ = t;\n    false"),
    # the allow-list's committed baseline (item 286 review, finding F1): with the baseline taken from the NEW
    # content every write compares equal to itself, so an agent could widen the list in place
    ("R-P 21 the allow-list baseline is the new content (the comparison is dropped)", "allow baseline",
     "    let old: Vec<&str> = base.lines().collect();",
     "    let old: Vec<&str> = new.lines().collect();"),
    # a READ whose text carries a `model = "..."` line is not a model operand (item 286 review, finding F2):
    # judging the command's configuration lines again refuses grep/sed/git log/echo
    ("R-M 19 a read is judged as a model operand again", "read is not an operand",
     "if let Some(m) = model_launch_refusal(&strip_sed_patterns(&judged_text(command, false)), now) {",
     "if let Some(m) = model_pool_refusal(&strip_sed_patterns(&judged_text(command, false)), now) {"),
    # ---------------- R-X ----------------
    # the comma-clause bound (Orca item 308, follow-up finding 1): without the adjacency requirement and the
    # withdrawal by a later loop, `max 2 attempts, rounds are unlimited` and `max 3 rounds, then keep going until
    # green` are allowed, and the two rows added for them go red.
    ("R-X 1 a bound is adjacent to 'rounds' and is not withdrawn by a later loop", "comma-clause bound",
     "    let rest = &l[pos..];\n    !UNBOUNDED_QUALIFIERS.iter().any(|q| rest.contains(*q))\n        && !LOOP_PHRASES.iter().any(|p| contains_phrase(rest, p))",
     "    true"),
]


def run_tests():
    p = subprocess.run(
        ["cargo", "test", "--release", "-p", "telos-harness", "--test", "r_p_table", "--test", "r_m_table", "--test", "r_x_table"],
        capture_output=True, text=True)
    out = p.stdout + p.stderr
    rows = re.findall(r"(\d+) row\(s\) wrong", out)
    failed_tests = re.findall(r"^test (\S+) \.\.\. FAILED", out, re.M)
    return p.returncode, rows, failed_tests, out


results = []
ONLY = sys.argv[1] if len(sys.argv) > 1 else None
if ONLY == "--check-anchors":
    # no cargo: every mutation's source text must still be in the source, exactly once, or the control is no control
    applied = 0
    for m in MUTATIONS:
        pairs = m[2] if isinstance(m[2], list) else [(m[2], m[3])]
        if all(original.count(o) == 1 for o, _ in pairs):
            applied += 1
        else:
            print(f"  DOES NOT APPLY (or is not unique): {m[0]}")
    print(f"{applied} of {len(MUTATIONS)} mutation anchors apply, each exactly once")
    sys.exit(0 if applied == len(MUTATIONS) else 1)
for m in MUTATIONS:
    if ONLY and ONLY not in m[0]:
        continue
    name, tag, old, new = m[0], m[1], m[2], m[3]
    policy_patches = list(m[4:])
    src_patches = old if isinstance(old, list) else [(old, new)]
    missing = [o for o, _ in src_patches if o not in original]
    if missing:
        results.append((name, "MUTATION DID NOT APPLY (source text not found)", "", ""))
        continue
    patched_policy = policy_original
    for po, pn in policy_patches:
        if po not in patched_policy:
            results.append((name, "MUTATION DID NOT APPLY (policy text not found)", "", ""))
            break
        patched_policy = patched_policy.replace(po, pn, 1)
    else:
        patched_src = original
        for so, sn in src_patches:
            patched_src = patched_src.replace(so, sn, 1)
        open(SRC, "w").write(patched_src)
        open(POLICY, "w").write(patched_policy)
        code, rows, failed, out = run_tests()
        open(SRC, "w").write(original)
        open(POLICY, "w").write(policy_original)
    rows_total = sum(int(r) for r in rows)
    results.append((name, "RED" if code != 0 else "GREEN (control failed!)", str(rows_total), "; ".join(failed)[:160]))

print("\n=== MUTATION TABLE ===")
for name, verdict, rows, tests in results:
    print(f"{verdict:24} rows_red={rows:>4}  {name}   [{tests}]")
red = sum(1 for r in results if r[1] == "RED")
print(f"\n{red} of {len(results)} mutations turned at least one row red")
