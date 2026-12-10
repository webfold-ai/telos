#!/usr/bin/env python3
"""The twin map between a tree that still names real infrastructure and the documentation vectors (Orca item 331).

This tool carries NO real value. Run against a ref that still carries them, it discovers each real value by its ROLE
(the first forbidden network, the staging VLAN, the guest the table moves, ...), derives the documentation twin of
each role by rule, and then:

    python3 tools/owner-floors/twin_map.py apply  --from <ref>        sanitise the tracked files in place (the migration)
    python3 tools/owner-floors/twin_map.py verify --from <ref>        every tracked file, and every table the generator
                                                                      emits, equals the pristine one under the twin
                                                                      map: line for line, so row for row
    python3 tools/owner-floors/twin_map.py replace-text --from <ref> [--mask]
                                                                      the expressions for `git filter-repo
                                                                      --replace-text`. Run this ONLY in a private clone:
                                                                      without --mask the output names the real values.

`apply` and `verify` print counts and the synthetic side of the map only. A twin keeps its role's shape: the same
prefix length and host part, the same `vmbr<digits>` form, the same digit count for a VLAN, a CT id or a node name,
and the same NUMBER OF CHARACTERS wherever the generator's row rotation reads a template's length.

    forbidden net 1 / 2   -> 192.0.2.0/24 (RFC 5737 TEST-NET-1) / 198.18.0.0/24 (RFC 2544 benchmarking)
    staging / production  -> 198.51.100.0/24 (TEST-NET-2) / 203.0.113.0/24 (TEST-NET-3)
    any other private /24 -> 198.18.<n>.0/24 (RFC 2544 benchmarking; the untagged bridge's own net is .1)
    (the second forbidden network takes an RFC 2544 block because its prefix must stay 8 characters: the generator
    rotates its vectors by the LENGTH of a command template that embeds one of its addresses)
    forbidden VLAN        -> 58        staging / production VLAN -> 362 / 364
    forbidden bridges     -> vmbr9 (the `vmbr`-shaped one) and testwan (the named one); the untagged bridge -> vmbr8
    CT ids                -> the same digit count, no digit of the original
    host names            -> plain words built on the documentation guest markers (placement.json)
"""
import argparse
import collections
import difflib
import hashlib
import os
import re
import subprocess
import sys

FLOOR = "telos-harness/src/owner_floor.rs"
GEN = "tools/owner-floors/gen_tables.py"
RC_TABLE = "telos-harness/tests/r_c_table.tsv"
RC_HOSTS = "telos-harness/tests/r_c_hosts.tsv"
DOC = "docs/OWNER-FLOORS.md"
TARGETS = [GEN, "tools/owner-floors/mutation_controls.py", FLOOR, "telos-harness/tests/r_p_table.rs",
           "telos-hook/tests/r_p_table.rs", RC_TABLE, RC_HOSTS, DOC, "telos-hook/src/memory_tools.rs"]
# emitted by gen_tables.py: verified, never sanitised
GENERATED = ["telos-harness/tests/r_p_table.tsv", "telos-harness/tests/r_m_table.tsv", "telos-harness/tests/r_m_exhausted.tsv"]

NET_TWINS = ["192.0.2", "198.18.0"]                         # forbidden net 1 (TEST-NET-1), forbidden net 2 (RFC 2544)
SEGMENT_TWINS = {"staging": "198.51.100", "production": "203.0.113"}  # TEST-NET-2, TEST-NET-3
OTHER_NET = "198.18"                                          # RFC 2544: the untagged bridge's net is .1, any later one is .n
VLAN_TWINS = {"forbidden": "58", "staging": "362", "production": "364"}  # no twin contains a real VLAN's digits
BRIDGE_TWINS = {"first": "9", "untagged": "8", "named": "testwan"}
ID_TWINS = ["204", "431", "8123", "736", "742", "843", "915", "284", "295", "160", "482", "906", "357", "571", "829"]
GUEST_PREFIX_TWINS = ["doc-", "example-", "sample-", "demo-", "tutorial-", "placeholder-"]
GUEST_NAME_TWINS = ["alphaone", "betatwo", "gamma-svc", "deltathree", "epsilonfour"]
NODE_TWIN = "host"
BOX_USER_TWIN = "admin"
PHRASES = {}  # prose fragments that embed a discovered value are built in Twins.__init__, never written here
WORDS = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"]


def is_private(a, b, c):
    """RFC 1918."""
    return a == 10 or (a == 172 and 16 <= b <= 31) or (a == 192 and b == 168)


def git_show(ref, path):
    return subprocess.run(["git", "show", f"{ref}:{path}"], capture_output=True, text=True, check=True).stdout


def read(path):
    with open(path, encoding="utf-8") as fh:
        return fh.read()


class Twins:
    """The role -> twin map, discovered from the tree at `ref`. Real values live in this object only."""

    def __init__(self, ref):
        self.ref = ref
        pristine = {p: git_show(ref, p) for p in TARGETS}
        floor, gen, rc, hosts = pristine[FLOOR], pristine[GEN], pristine[RC_TABLE], pristine[RC_HOSTS]
        everything = "\n".join(pristine[p] for p in TARGETS)
        self.nets, self.vlans, self.bridge, self.ids = {}, {}, {}, {}
        self.hosts, self.markers, self.nodes, self.users, self.phrases = {}, {}, {}, {}, dict(PHRASES)

        for i, t in enumerate(re.findall(r"\(\[(\d+), (\d+), (\d+), (\d+)\], (\d+)\)",
                                         re.search(r"FORBIDDEN_NETS: &\[\(\[u8; 4\], u8\)\] = &\[(.*?)\];", floor).group(1))):
            self.nets[tuple(int(x) for x in t[:3])] = f"forbidden{i + 1}"
        for role, const in (("staging", "STAGING_NET"), ("production", "PRODUCTION_NET")):
            t = re.search(re.escape(const) + r": \(\[u8; 4\], u8\) = \(\[(\d+), (\d+), (\d+), (\d+)\], (\d+)\);", floor)
            self.nets[tuple(int(x) for x in t.groups()[:3])] = role
        for a, b, c in dict.fromkeys(re.findall(r"(?<![\d.])(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.\d{1,3}(?![\d.])", everything)):
            key = (int(a), int(b), int(c))
            if key not in self.nets and is_private(*key):
                self.nets[key] = f"other{len([r for r in self.nets.values() if r.startswith('other')]) + 1}"
        for role, const in (("forbidden", "FORBIDDEN_VLAN"), ("staging", "STAGING_VLAN"), ("production", "PRODUCTION_VLAN")):
            self.vlans[role] = re.search(re.escape(const) + r": u16 = (\d+);", floor).group(1)
        bf = re.search(r"pub fn bridge_forbidden.*?n == \"([^\"]+)\" \|\| n == \"([^\"]+)\"", floor, re.S)
        self.bridge["first"], self.bridge["named"] = bf.group(1).removeprefix("vmbr"), bf.group(2)
        claimed = {self.bridge["first"], *self.vlans.values()}
        for digits, a, b, c in dict.fromkeys(re.findall(r"bridge=vmbr(\d+),ip=(\d+)\.(\d+)\.(\d+)\.\d+/24", gen)):
            key = (int(a), int(b), int(c))
            if digits not in claimed and self.nets.get(key, "").startswith("other"):
                self.bridge["untagged"] = digits
                self.nets[key] = "untagged"
        for n, key in enumerate(sorted((k for k, r in self.nets.items() if r.startswith("other")), key=lambda k: self.nets[k]), 1):
            self.nets[key] = f"other{n}"
        body = re.search(r"pub fn webfold_guest.*?\n\}", floor, re.S).group(0)
        arrays = re.findall(r'\[("[^"]*"(?:, "[^"]*")*)\]', body)
        self.prefixes = re.findall(r'"([^"]+)"', arrays[0])
        self.names = re.findall(r'"([^"]+)"', arrays[1])
        self.markers.update(zip(self.prefixes, GUEST_PREFIX_TWINS))
        self.markers.update(zip(self.names, GUEST_NAME_TWINS))
        pool = list(ID_TWINS)
        known = re.findall(r'"(\d+)"', re.search(r"KNOWN_NON_WEBFOLD_VMIDS: &\[&str\] = &\[(.*?)\];", floor).group(1))
        for real in known + [re.search(r'"pct set (\d+) \{host\}\{net\}"', gen).group(1)]:
            self.ids[real] = pool.pop(0)
        for real in dict.fromkeys(re.findall(r"\bCT(\d+)\b", everything) + re.findall(r"pct exec (\d+)", everything)):
            if real not in self.ids:
                self.ids[real] = pool.pop(0) if pool else "9" + real[-2:].ljust(2, "0")
        nodes = re.findall(r"root@([a-z][a-z0-9]*)", gen + floor) + re.findall(r"/nodes/([A-Za-z][A-Za-z0-9_-]*)/", gen) \
            + re.findall(r"pct move \d+ ([a-z][a-z0-9]*) ", gen)
        nodes = [n for n in dict.fromkeys(nodes) if not n.startswith(NODE_TWIN)]
        common = os.path.commonprefix([re.match(r"[a-z]+", n).group(0) for n in nodes]) if nodes else ""
        self.nodes = {n: NODE_TWIN + n[len(common):] for n in nodes if n.startswith(common)}
        # Prose fragments that embed a discovered value: a node name before "containers", and a host table
        # row's service fragment (CT<id>-<fragment>-probed...). Built here, never written in this file; both
        # twins are documentation that the table already publishes.
        self.phrases.update({f"{n} containers": "container hosts" for n in self.nodes if f"{n} containers" in everything})
        for row in pristine[RC_HOSTS].splitlines():
            m = re.match(r"\d+\tCT\d+-([a-z][a-z0-9-]*?)-probed", row)
            if m:
                self.phrases[m.group(1)] = "keeperd-m2"
        self._hosts(everything)
        self.users = dict.fromkeys(re.findall(r"ssh -A ([\w.-]+)@\d+\.\d+\.\d+\.\d+", rc), BOX_USER_TWIN)
        # the exact tokens: host names, the named bridge, users, and a guest name used as a word (node names are
        # their own pass: a node name may START a hyphenated row name)
        self.exact = dict(self.hosts)
        self.exact[self.bridge["named"]] = BRIDGE_TWINS["named"]
        self.exact.update(self.users)
        for n in self.names:
            self.exact.setdefault(n, self.markers[n])

    def _hosts(self, everything):
        ordinal = collections.Counter()

        def twin(h):
            low = h.lower()
            for k, p in enumerate(self.prefixes):
                if low.startswith(p):
                    suffix = low[len(p):]
                    if suffix and (len(suffix) == 1 or suffix.isdigit()):
                        return self.markers[p] + suffix
                    ordinal[k] += 1
                    return self.markers[p] + WORDS[(ordinal[k] - 1) % len(WORDS)]
            for n in self.names:
                if n in low:
                    return self.markers[n]
            ordinal["tenant"] += 1
            return "tenant-" + WORDS[(ordinal["tenant"] - 1) % len(WORDS)]

        for h in dict.fromkeys(re.findall(r"--hostname[= ]([A-Za-z0-9_-]+)", everything)):
            t = self.hosts.get(h.lower()) or twin(h)
            self.hosts[h.lower()] = t
            self.hosts[h] = t.upper() if h == h.upper() else t

    # ---- the map -----------------------------------------------------------------------------------

    def net_twin(self, key):
        role = self.nets.get(key)
        if role is None:
            if not is_private(*key):
                return None
            # a private /24 no role claims (a negative example in a test): its own documentation /24, in order of discovery
            n = len([r for r in self.nets.values() if r.startswith("other")]) + 1
            role = self.nets[key] = f"other{n}"
        if role.startswith("forbidden"):
            return NET_TWINS[int(role[-1]) - 1]
        if role in SEGMENT_TWINS:
            return SEGMENT_TWINS[role]
        return f"{OTHER_NET}.1" if role == "untagged" else f"{OTHER_NET}.{int(role[5:]) + 1}"

    def map_digits(self, digits):
        """The twin of a bridge / VLAN digit run. An exact role keeps its twin; a run that merely CONTAINS a role's
        digits keeps the containment (`...<vlan><digit>` -> `...<twin><digit>`): still almost the forbidden one, and still not it."""
        exact = {self.vlans["forbidden"]: VLAN_TWINS["forbidden"], self.vlans["staging"]: VLAN_TWINS["staging"],
                 self.vlans["production"]: VLAN_TWINS["production"], self.bridge["first"]: BRIDGE_TWINS["first"]}
        if "untagged" in self.bridge:
            exact[self.bridge["untagged"]] = BRIDGE_TWINS["untagged"]
        if digits in exact:
            return exact[digits]
        roles = sorted(exact, key=len, reverse=True)
        out, i = [], 0
        while i < len(digits):
            for r in roles:
                if digits.startswith(r, i):
                    out.append(exact[r])
                    i += len(r)
                    break
            else:
                out.append(digits[i])
                i += 1
        return "".join(out)

    # ---- the sanitising passes ---------------------------------------------------------------------

    def sanitize(self, text, record=None):
        """`text` with every real value replaced by its twin. `record` (a list) collects the `(old, new)` pairs made."""
        counts = collections.Counter()

        def keep(old, new, kind):
            counts["replacements"] += 1
            if record is not None:
                record.append((old, new, kind))

        def swap(m, group, new_value):
            """The whole match with capture `group` replaced: context a pattern consumed is kept, character for character."""
            whole = m.group(0)
            return whole[:m.start(group) - m.start(0)] + new_value + whole[m.end(group) - m.start(0):]

        def addr(m):
            key = tuple(int(x) for x in m.group(1, 2, 3))
            if not is_private(*key):
                return m.group(0)
            new = f"{self.net_twin(key)}.{int(m.group(4))}"
            keep(m.group(0), new, "address")
            return new

        def octets(m):
            if not is_private(*(int(x) for x in m.group(1, 2, 3))):
                return m.group(0)
            new = "[" + self.net_twin(tuple(int(x) for x in m.group(1, 2, 3))).replace(".", ", ") + f", {int(m.group(4))}]"
            keep(m.group(0), new, "octets")
            return new

        def bridge(m):
            # the pattern is exactly `prefix digits [. digits]` in any letter case: nothing else is consumed
            new = f"{m.group(1)}{self.map_digits(m.group(2))}" + (f".{self.map_digits(m.group(3))}" if m.group(3) is not None else "")
            if new != m.group(0):
                keep(m.group(0), new, "bridge")
            return new

        def vlan_number(m):
            if m.group(2) not in self.vlans.values():
                return m.group(0)
            new = swap(m, 2, self.map_digits(m.group(2)))
            keep(m.group(0), new, "context")
            return new

        def vmid(m):
            if m.group(2) not in self.ids:
                return m.group(0)
            new = swap(m, 2, self.ids[m.group(2)])
            keep(m.group(0), new, "context")
            return new

        def exact(m):
            new = self.exact[m.group(0)]
            keep(m.group(0), new, "token")
            return new

        def node(m):
            new = self.nodes[m.group(0)]
            keep(m.group(0), new, "node")
            return new

        # Context passes first, on pristine text, so a recorded pair never mixes a twin with a real value (the
        # pairs are the history rewrite's expressions). None of them depends on another pass.
        for real, twin in self.phrases.items():
            for _ in range(text.count(real)):
                keep(real, twin, "phrase")
            text = text.replace(real, twin)
        # a remediation `s/<forbidden vlan>/<next tag>/`: the forbidden tag and the tag after it keep that relation
        def sed_tag(m):
            if m.group(2) != self.vlans["forbidden"]:
                return m.group(0)
            twin = self.map_digits(m.group(2))
            new = f"{m.group(1)}{twin}/{int(twin) + 1}/"
            keep(m.group(0), new, "context")
            return new

        text = re.sub(r"(s/)(\d+)/(\d+)/", sed_tag, text)
        for pat in (r"(tag=)(\d+)", r"(VLAN )(\d+)", r"(or )(\d+)(?= \(production\))", r"(Some\()(\d+)(?=\))",
                    r"(bridge_carries_vlan\(\"[^\"]*\", )(\d+)\)", r"(const (?:STAGING|PRODUCTION|FORBIDDEN)_VLAN: u16 = )(\d+)"):
            text = re.sub(pat, vlan_number, text)
        for pat in (r"((?:\b(?:pct|qm) (?:set|create|restore|clone|move|config|status|exec)) )(\d+)",
                    r"(/(?:lxc|qemu)/)(\d+)", r"(\bCT)(\d+)", r"(\bCT )(\d+)"):
            text = re.sub(pat, vmid, text)
        # Then the value tokens.
        text = re.sub(r"(?<![\d.])(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?![\d.])", addr, text)
        text = re.sub(r"(?<!\d)\[(\d{1,3}), (\d{1,3}), (\d{1,3}), (\d{1,3})\]", octets, text)
        alts = "|".join(re.escape(a) for a in sorted(self.exact, key=len, reverse=True))
        text = re.sub(r"(?<![A-Za-z0-9_\-])(" + alts + r")(?![A-Za-z0-9_\-])", exact, text)
        alts = "|".join(re.escape(a) for a in sorted(self.nodes, key=len, reverse=True))
        text = re.sub(r"(?<![A-Za-z0-9_\-])(" + alts + r")(?![A-Za-z0-9_])", node, text) if alts else text
        # a guest PREFIX as a bare marker (`zz-*`, "zz-", a list of prefixes in prose): never inside the `--zz-segment` flag
        for p in self.prefixes:
            text, n = re.subn(r"(?<![A-Za-z0-9_\-])" + re.escape(p) + r"(?=[`\"'*,;)])", lambda m, p=p: self.markers[p], text)
            counts["replacements"] += n
            if record is not None:
                record.extend([(p, self.markers[p], "marker")] * n)
        text = re.sub(r"(?<![A-Za-z0-9_])((?:vmbr|vlan|br))(\d+)(?:\.(\d+))?(?![A-Za-z0-9_])", bridge, text, flags=re.IGNORECASE)
        return text, counts

    def residuals(self, text):
        """What a sanitised text still carries, counted by class: a real address, a real bridge in any letter case,
        a real host name, node name or user in any letter case, a real CT id in a command context, a real VLAN number
        in a `tag=` / `VLAN` context. Zero of each is the pass condition; nothing here is printed by value."""
        left = collections.Counter()
        for a, b, c, _ in re.findall(r"(?<![\d.])(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?![\d.])", text):
            if is_private(*(int(x) for x in (a, b, c))):
                left["address"] += 1
        for a, b, c, _ in re.findall(r"(?<!\d)\[(\d{1,3}), (\d{1,3}), (\d{1,3}), (\d{1,3})\]", text):
            if is_private(*(int(x) for x in (a, b, c))):
                left["octets"] += 1
        lower = text.lower()
        shaped = [("vmbr", self.bridge["first"]), ("vlan", self.vlans["forbidden"]), ("br", self.vlans["forbidden"]),
                  ("vmbr", self.vlans["staging"]), ("vmbr", self.vlans["production"])]
        if "untagged" in self.bridge:
            shaped.append(("vmbr", self.bridge["untagged"]))
        for prefix, digits in shaped:
            left["bridge"] += len(re.findall(r"(?<![a-z0-9_])" + prefix + digits + r"(?![0-9])", lower))
        for name in [self.bridge["named"], *self.hosts, *self.markers, *self.users]:
            left["name"] += len(re.findall(r"(?<![a-z0-9_\-])" + re.escape(name.lower()) + r"(?![a-z0-9_\-])", lower))
        for name in self.nodes:
            left["name"] += len(re.findall(r"(?<![a-z0-9_\-])" + re.escape(name.lower()) + r"(?![a-z0-9_])", lower))
        for pat in (r"(?:\b(?:pct|qm) (?:set|create|restore|clone|move|config|status|exec) )(\d+)",
                    r"/nodes/[\w-]+/(?:lxc|qemu)/(\d+)", r"\bCT(\d+)"):
            left["ct-vm-id"] += sum(1 for i in re.findall(pat, text) if i in self.ids)
        left["vlan"] += sum(1 for pair in re.findall(r"tag=(\d+)|VLAN (\d+)", text) for i in pair if i in self.vlans.values())
        return +collections.Counter({k: v for k, v in left.items() if v})

    # ---- the history rewrite: `git filter-repo --replace-text` expressions ---------------------------

    def expressions(self):
        """(pattern, replacement) regex pairs for every real value in the tree at `ref`, applied in this order."""
        record = []
        for path in TARGETS:
            self.sanitize(git_show(self.ref, path), record)
        out, seen = [], set()
        for old, new, kind in sorted(set(record), key=lambda kv: (-len(kv[0]), kv[0])):
            # the anchors are the matching pass's own, so an expression rewrites exactly what the pass rewrote
            word_head, word_tail = r"(?<![\w\-])", r"(?![\w\-])"
            if kind == "address":
                head, tail = r"(?<![\d.])", r"(?![\d.])"
            elif kind == "octets" or kind == "phrase":
                head = tail = ""
            elif kind == "node":
                head, tail = word_head, r"(?!\w)"
            elif kind == "marker":
                head, tail = word_head, r"(?=[`\"'*,;)])"
            elif kind == "bridge":
                head, tail = r"(?<![A-Za-z0-9_])", r"(?![A-Za-z0-9_])"
            else:  # a token, or a `tag=<vlan>` / `pct set <id>` / `VLAN <vlan>` context: word-boundary head, digit-boundary tail
                head = word_head if re.match(r"[\w\-]", old) else ""
                tail = r"(?![\d.])" if old[-1].isdigit() else word_tail if re.match(r"[\w\-]", old[-1]) else ""
            pattern = head + re.escape(old) + tail
            if pattern not in seen:
                seen.add(pattern)
                out.append((pattern, new))
        return out

    @staticmethod
    def apply_expressions(text, expressions):
        for pattern, new in expressions:
            text = re.sub(pattern, lambda _m, new=new: new, text)
        return text


def describe(twins):
    print("the synthetic side of the map (roles only):")
    for key, role in sorted(twins.nets.items(), key=lambda kv: kv[1]):
        print(f"  network {role:11} -> {twins.net_twin(key)}.0/24")
    for role, digits in twins.vlans.items():
        print(f"  vlan {role:11} -> {VLAN_TWINS[role]}")
    print(f"  bridges: the vmbr-shaped forbidden one -> vmbr{BRIDGE_TWINS['first']}, the named one -> {BRIDGE_TWINS['named']}"
          + (f", the untagged one -> vmbr{BRIDGE_TWINS['untagged']}" if "untagged" in twins.bridge else ""))
    for i, twin in enumerate(twins.ids.values()):
        print(f"  id #{i + 1} -> {twin}")
    for i, twin in enumerate(dict.fromkeys(twins.hosts.values())):
        print(f"  host name #{i + 1} -> {twin}")
    for i, twin in enumerate(dict.fromkeys(twins.markers.values())):
        print(f"  guest marker #{i + 1} -> {twin}")
    for i, twin in enumerate(dict.fromkeys(twins.nodes.values())):
        print(f"  node name #{i + 1} -> {twin}")
    print(f"  users -> {', '.join(dict.fromkeys(twins.users.values())) or '(none found)'}")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("command", choices=["apply", "verify", "replace-text"])
    ap.add_argument("--from", dest="ref", required=True, help="the ref that still carries the real values")
    ap.add_argument("--mask", action="store_true", help="replace-text: print a digest of each real value, never the value")
    args = ap.parse_args()
    twins = Twins(args.ref)
    print(f"roles discovered at {args.ref}: networks={len(twins.nets)} vlans={len(twins.vlans)} ids={len(twins.ids)} "
          f"host names={len(twins.hosts)} guest markers={len(twins.markers)} node names={len(twins.nodes)} users={len(twins.users)}")
    if args.command == "apply":
        describe(twins)
        for path in TARGETS:
            before = read(path)
            if before != git_show(args.ref, path):
                print(f"  {path}: not at {args.ref} in the working tree, left alone")
                continue
            after, counts = twins.sanitize(before)
            print(f"  {path}: {counts['replacements']} replacements; still carried, by class: {dict(twins.residuals(after)) or 'nothing'}")
            with open(path, "w", encoding="utf-8") as fh:
                fh.write(after)
        return 0
    if args.command == "verify":
        expressions = twins.expressions()
        print(f"  twin map: {len(expressions)} anchored expressions")
        for path in TARGETS + GENERATED:
            expected = twins.apply_expressions(git_show(args.ref, path), expressions)
            actual = read(path)
            note = ""
            if path.endswith(".tsv"):
                rows = [l for l in actual.split("\n") if l.strip() and not l.startswith("#")]
                per = collections.Counter(l.split("\t")[0] for l in rows)
                note = f" ({len(rows)} rows, per expected exit code {dict(sorted(per.items()))})"
            if expected == actual:
                print(f"  {path}: IDENTICAL to {args.ref} under the twin map ({len(actual.splitlines())} lines){note}")
            else:
                diff = list(difflib.unified_diff(expected.split("\n"), actual.split("\n"), lineterm="", n=0))
                minus = sum(1 for d in diff if d.startswith("-") and not d.startswith("---"))
                plus = sum(1 for d in diff if d.startswith("+") and not d.startswith("+++"))
                print(f"  {path}: DIFFERS from {args.ref} under the twin map by {plus} added and {minus} removed lines "
                      f"(edits beyond the twin map){note}")
        return 0
    out = ["# git filter-repo --replace-text expressions for the history rewrite (Orca item 331).",
           "# Generated from the tree that still carried the values: one anchored expression per real value, in the order",
           "# the sanitising passes make them. Review in private, and run it only in the private clone: a blob that carries",
           "# a value this tree never had needs an expression of its own (the classes are in tools/owner-floors/exposure_scan.py)."]
    for pattern, new in twins.expressions():
        # --mask identifies an expression by a digest of its pattern: the pattern is the one place a real value appears
        shown = "sha256:" + hashlib.sha256(pattern.encode()).hexdigest()[:12] if args.mask else pattern
        out.append(f"regex:{shown}==>{new}")
    print("\n".join(out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
