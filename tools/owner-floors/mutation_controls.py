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
     "pub const FORBIDDEN_NETS: &[([u8; 4], u8)] = &[([10, 0, 63, 0], 24), ([10, 0, 103, 0], 24)];",
     "pub const FORBIDDEN_NETS: &[([u8; 4], u8)] = &[];"),
    ("R-P 2  drop the 10.0.103.0/24 half of the CIDR test", "management net",
     "pub const FORBIDDEN_NETS: &[([u8; 4], u8)] = &[([10, 0, 63, 0], 24), ([10, 0, 103, 0], 24)];",
     "pub const FORBIDDEN_NETS: &[([u8; 4], u8)] = &[([10, 0, 63, 0], 24)];"),
    ("R-P 3  allow twnprod", "twnprod",
     'n == "vmbr0" || n == "twnprod" || bridge_carries_vlan(&n, FORBIDDEN_VLAN)',
     'n == "vmbr0" || bridge_carries_vlan(&n, FORBIDDEN_VLAN)'),
    ("R-P 4  allow vmbr0", "vmbr0",
     'n == "vmbr0" || n == "twnprod" || bridge_carries_vlan(&n, FORBIDDEN_VLAN)',
     'n == "twnprod" || bridge_carries_vlan(&n, FORBIDDEN_VLAN)'),
    ("R-P 5  drop the VLAN 63 bridge test", "vlan63 bridge",
     "n == \"vmbr0\" || n == \"twnprod\" || bridge_carries_vlan(&n, FORBIDDEN_VLAN)",
     'n == "vmbr0" || n == "twnprod"'),
    ("R-P 6  drop the tag=63 test", "tag=63",
     '    if op.tag == Some(FORBIDDEN_VLAN) {\n        return Some("tag=63".into());\n    }\n',
     ""),
    ("R-P 7  ignore gw= (only ip= is judged)", "gw",
     'for (k, v) in [("ip", &op.ip), ("gw", &op.gw)] {',
     'for (k, v) in [("ip", &op.ip)] {'),
    ("R-P 8  invert the Webfold hostname match", "hostname",
     '["wf-", "webfold-", "openlane-", "lorelake-"].iter().any(|p| n.starts_with(p))',
     '["wf-", "webfold-", "openlane-", "lorelake-"].iter().all(|p| !n.starts_with(p))'),
    ("R-P 9  drop the unknown-target default refusal", "default refuse",
     "    if target == Target::Unknown && marker.is_none() {",
     "    if false && target == Target::Unknown && marker.is_none() {"),
    ("R-P 10 let the marker buy a forbidden segment", "marker",
     "    if let Some(what) = what {\n        return Some(format!(\"{shape} on a forbidden segment ({what}). {PLACEMENT_REMEDY}.\"));\n    }",
     "    let _ = what;"),
    ("R-P 11 forget the two known non-Webfold ids", "known ids",
     'pub const KNOWN_NON_WEBFOLD_VMIDS: &[&str] = &["117", "592"];',
     'pub const KNOWN_NON_WEBFOLD_VMIDS: &[&str] = &[];'),
    ("R-P 12 the deployment tree is never recognised", "deploy tree",
     '    p.split(\'/\').any(|seg| seg == "deploy")',
     '    let _ = &p;\n    false'),
    ("R-P 13 the forbidden literal is never found", "literal",
     "pub fn forbidden_literal(text: &str) -> Option<String> {\n    let lower = text.to_ascii_lowercase();",
     "pub fn forbidden_literal(text: &str) -> Option<String> {\n    if !text.is_empty() { return None; }\n    let lower = text.to_ascii_lowercase();"),
    ("R-P 14 drop the vlan63 literal", "vlan63 literal",
     'for lit in ["bridge=vmbr0", "bridge=twnprod", "vlan63"] {',
     'for lit in ["bridge=vmbr0", "bridge=twnprod"] {'),
    ("R-P 15 the allow-list permits everything", "allow-list",
     "pub fn allowed_by(entries: &[String], path: &str, text: &str) -> bool {\n    if entries.is_empty() {\n        return false;\n    }",
     "pub fn allowed_by(entries: &[String], path: &str, text: &str) -> bool {\n    let _ = (entries, path, text);\n    return true;\n    #[allow(unreachable_code)]\n    if entries.is_empty() {\n        return false;\n    }"),
    ("R-P 16 skip the write-tool path entirely", "write tool",
     "    if is_edit {\n        let path = edit_path(input);",
     "    if is_edit {\n        return None;\n        #[allow(unreachable_code)]\n        let path = edit_path(input);"),
    ("R-P 17 skip the shell write path entirely", "shell write",
     "    for cand in write_candidates(command) {\n        if let Some(m) = write_refusal(&cand.paths, &cand.text, cand.opaque) {",
     "    for cand in write_candidates(command).into_iter().take(0) {\n        if let Some(m) = write_refusal(&cand.paths, &cand.text, cand.opaque) {"),
    ("R-P 18 the marker accepts any segment name", "marker value",
     '                "staging" => "staging",\n                "production" => "production",\n                _ => "invalid",',
     '                "staging" => "staging",\n                "production" => "production",\n                _ => "staging",'),
    # ---------------- R-M ----------------
    ("R-M 1  accept a banned pool with a suffix (code and policy)", "banned suffix",
     'if let Some(banned) = BANNED_POOLS.iter().find(|b| op == **b || op.starts_with(&format!("{b}/"))) {',
     'if let Some(banned) = BANNED_POOLS.iter().find(|b| op == **b) {',
     ('[[pool]]\nname = "kimi-coding"\nstate = "banned"\n', ''),
     ('[[pool]]\nname = "kimi"\nstate = "banned"\n', ''),
     ('[[pool]]\nname = "moonshotai"\nstate = "banned"\n', '')),
    ("R-M 2  drop the kimi-coding ban (code and policy)", "kimi-coding",
     'pub const BANNED_POOLS: &[&str] = &["kimi-coding", "kimi", "moonshotai"];',
     'pub const BANNED_POOLS: &[&str] = &["kimi", "moonshotai"];',
     ('[[pool]]\nname = "kimi-coding"\nstate = "banned"\n', '')),
    ("R-M 3  drop the moonshotai ban (code and policy)", "moonshotai",
     'pub const BANNED_POOLS: &[&str] = &["kimi-coding", "kimi", "moonshotai"];',
     'pub const BANNED_POOLS: &[&str] = &["kimi-coding", "kimi"];',
     ('[[pool]]\nname = "moonshotai"\nstate = "banned"\n', '')),
    ("R-M 4  drop every ban (code and policy)", "all bans",
     'pub const BANNED_POOLS: &[&str] = &["kimi-coding", "kimi", "moonshotai"];',
     'pub const BANNED_POOLS: &[&str] = &[];',
     ('[[pool]]\nname = "kimi-coding"\nstate = "banned"\n', ''),
     ('[[pool]]\nname = "kimi"\nstate = "banned"\n', ''),
     ('[[pool]]\nname = "moonshotai"\nstate = "banned"\n', '')),
    ("R-M 5  ignore `until` (an exhausted pool never lapses)", "until",
     "                Some(until) if now < until => {",
     "                Some(until) if now < until || until > 0 => {"),
    ("R-M 6  an exhausted pool is never refused", "exhausted",
     '            "exhausted" => match p.until.as_deref().and_then(rfc3339_to_unix) {',
     '            "exhausted" if false => match p.until.as_deref().and_then(rfc3339_to_unix) {'),
    ("R-M 7  -m is not read as a model", "-m",
     '        if l == "-m" {',
     '        if false && l == "-m" {'),
    ("R-M 8  --agent is not read as a model", "--agent",
     'for flag in ["--model", "--agent"] {',
     'for flag in ["--model"] {'),
    ("R-M 9  the --model=X form is not read", "--model=",
     '            if let Some(v) = l.strip_prefix(&format!("{flag}=")) {',
     '            if let Some(v) = l.strip_prefix(&format!("{flag}=")).filter(|_| false) {'),
    ("R-M 10 the configuration line is not read", "config line",
     "    // configuration lines\n",
     "    // configuration lines\n    return out;\n"),
    ("R-M 11 the case is not normalised (operand and pool)", "case",
     [('out.push(v.to_ascii_lowercase());', 'out.push(v.clone());'),
      ('.replace("\\\\/", "/").to_ascii_lowercase();', '.replace("\\\\/", "/");')],
     None),
    ("R-M 12 the escaped slash is not normalised", "escaped slash",
     '.replace("\\\\/", "/").to_ascii_lowercase();',
     '.to_ascii_lowercase();'),
    ("R-M 13 the allowed models are refused instead", "allowed models",
     "        if models.contains(&op) {\n            continue;\n        }",
     "        if models.contains(&op) {\n            return Some(format!(\"the model pool `{op}` is refused. {POOL_REMEDY}.\"));\n        }"),
    ("R-M 14 the policy file is empty", "policy",
     'pub const POOLS_POLICY: &str = include_str!("../policy/pools.toml");',
     'pub const POOLS_POLICY: &str = "";'),
    ("R-M 15 skip the model check on a write payload", "write payload",
     "        if let Some(m) = model_pool_refusal(&text, now) {\n            return Some(Refusal::new(\"R-M\", m));\n        }",
     "        let _ = &text;"),
]


def run_tests():
    p = subprocess.run(
        ["cargo", "test", "-p", "telos-harness", "--test", "r_p_table", "--test", "r_m_table"],
        capture_output=True, text=True)
    out = p.stdout + p.stderr
    rows = re.findall(r"(\d+) row\(s\) wrong", out)
    failed_tests = re.findall(r"^test (\S+) \.\.\. FAILED", out, re.M)
    return p.returncode, rows, failed_tests, out


results = []
ONLY = sys.argv[1] if len(sys.argv) > 1 else None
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
