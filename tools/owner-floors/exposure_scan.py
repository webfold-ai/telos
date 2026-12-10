#!/usr/bin/env python3
"""Exposure scan: no private-shape literal remains in the tracked tree (Orca item 331).

    python3 tools/owner-floors/exposure_scan.py            # exit 0 when every class reads 0 hits
    python3 tools/owner-floors/exposure_scan.py --list     # also print `file:line [class]` for every hit

It never prints a matched value, and its pattern list carries none: a class is a SHAPE, and what is allowed is the
public vocabulary (the documentation placement policy and the table generator's invented spellings). A hit is a line
that carries:

  address            an RFC 1918 or RFC 6598 address, anywhere; or, in the owner-floor files, any address outside the
                     RFC 5737 documentation blocks and the RFC 2544 benchmarking block; or the same as an octet array
  bridge             a `vmbr<N>` / `vlan<N>` / `br<N>` token, or a `bridge=` / `bridge:` value, outside the vocabulary
  vlan               (owner-floor files only) a `tag=<n>` or `VLAN <n>` number that is not one of the policy's VLANs
  ct-vm-id           a CT or VM id after `pct|qm <sub>`, after `pct exec`, in `/lxc/<id>` or `/qemu/<id>`, or `CT<N>`,
                     outside the vocabulary
  node               a `/nodes/<name>/` or `root@<name>` host outside the vocabulary
  hostname           a `--hostname <name>` value outside the vocabulary
  user               the user of an `ssh ... <user>@<host>` command outside {root, admin}
  segment+address    a segment word (staging, production, hypervisor, management, build box, gateway, lab) within 60
                     characters of a non-documentation address
  home               a `/home/<name>` or `/Users/<name>` path whose name is not a placeholder

The scanner does not scan itself: its vocabulary is the list of what is allowed, and that list is documentation.
"""
import argparse
import collections
import json
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
POLICY = os.path.normpath(os.path.join(HERE, "..", "..", "telos-harness", "policy", "placement.json"))
FLOOR_FILES = ("telos-harness/src/owner_floor.rs", "docs/OWNER-FLOORS.md")
FLOOR_DIRS = ("tools/owner-floors/", "telos-harness/policy/", "telos-harness/tests/", "telos-hook/tests/")
DOC_NETS = [((192, 0, 2), 24), ((198, 51, 100), 24), ((203, 0, 113), 24), ((198, 18, 0), 15)]  # RFC 5737 x3, RFC 2544 (documentation of the allowed space; see is_documentation)
PLACEHOLDER_USERS = {"u", "user", "alice", "bob", "foo", "tester", "scratch", "example", "someone", "contributor"}
# spellings the tables use to prove that a near-miss is not a hit (the untagged bridge, a bridge that merely contains
# the forbidden VLAN's digits, an upper-case twin, a dotted form)
NEGATIVE_BRIDGES = {"vmbr8", "vmbr91", "vlan580", "vmbr8589", "vmbr9.58", "vmbr9.362", "vmbr8362", "vlan589", "vmbr98"}
INVENTED_IDS = {"700", "800", "801", "900", "901", "9000", "1", "2", "7"}   # the generator's and the unit tests' round ids
TWIN_IDS = {"8123", "736", "742", "843"}                                      # the CT ids of the documentation vectors
HOSTNAMES = {"doc-one", "example-one", "sample-1", "sample-2", "alphaone", "betatwo", "gamma-svc", "demo-a", "doc-x",
             "doc-two", "doc-three", "tenant-one", "tenant-two"}
NODES = {"host", "host1", "host2"}
USERS = {"root", "admin"}

IPV4 = re.compile(r"(?<![\d.])((\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3}))(?![\d.])")
OCTETS = re.compile(r"(?<!\d)\[(\d{1,3}), (\d{1,3}), (\d{1,3}), (\d{1,3})\]")
BRIDGE_TOKEN = re.compile(r"(?i)(?<![a-z0-9_])((?:vmbr|vlan|br))(\d+(?:\.\d+)?)(?![a-z0-9])")
# a `bridge=` / `bridge:` value that could be a bridge: bridge-shaped, or a lowercase word of four characters or more
# (the real cluster's custom bridge was such a word); a type name or a one-letter placeholder is not one
BRIDGE_ASSIGNED = re.compile(r"[Bb]ridge[=:]\s*[\"']?((?:vmbr|vlan|br)\d[\d.]*|[a-z][a-z0-9.-]{4,})(?![A-Za-z0-9_])")
# a `tag=<n>` or `VLAN <n>` number that is not one of the policy's VLANs (owner-floor files only)
VLAN_NUMBER = re.compile(r"(?:\btag=|\bVLAN )(\d+)")
ID_CONTEXTS = [re.compile(r"(?i)\b(?:pct|qm) (?:set|create|restore|clone|move|config|status|exec) (\d+)"),
               re.compile(r"/(?:lxc|qemu)/(\d+)"), re.compile(r"\bCT ?(\d+)"), re.compile(r"(?i)pct exec (\d+)")]
NODE = re.compile(r"/nodes/([A-Za-z0-9_-]+)/")
ROOT_AT = re.compile(r"(?<![\w.-])root@([A-Za-z][A-Za-z0-9-]*)")
HOSTNAME = re.compile(r"--hostname[= ]([A-Za-z0-9_-]+)")
SSH_USER = re.compile(r"(?:\bssh\b[^\n'|;&]*?\s)([A-Za-z][A-Za-z0-9_-]*)@")
HOME = re.compile(r"/(?:home|Users)/([A-Za-z][A-Za-z0-9_-]*)")
SEGMENT = re.compile(r"(?i)\b(staging|production|hypervisor|management|build[- ]box|gateway|lab)\b")


def is_private(a, b, c):
    """RFC 1918, or RFC 6598 shared address space."""
    return a == 10 or (a == 172 and 16 <= b <= 31) or (a == 192 and b == 168) or (a == 100 and 64 <= b <= 127)


def is_documentation(a, b, c):
    """The three RFC 5737 documentation /24 blocks and the RFC 2544 benchmarking /15."""
    return (a, b, c) in ((192, 0, 2), (198, 51, 100), (203, 0, 113)) or (a, b) == (198, 18)


class Vocabulary:
    def __init__(self):
        with open(POLICY, encoding="utf-8") as fh:
            policy = json.load(fh)
        self.vlans = {str(policy["forbidden_vlan"])} | {str(s["vlan"]) for s in policy["segments"]}
        self.bridges = {b.lower() for b in policy["forbidden_bridges"]} | {f"{p}{v}" for p in ("vmbr", "vlan", "br") for v in self.vlans} | NEGATIVE_BRIDGES
        self.ids = set(policy["known_non_webfold_vmids"]) | INVENTED_IDS | TWIN_IDS

    def bridge_ok(self, token):
        t = token.lower()
        if t in self.bridges:
            return True
        digits = t.split(".")[0]
        return any(digits.startswith(p) and digits[len(p):] in self.vlans for p in ("vmbr", "vlan", "br"))


def scan_line(line, vocab, strict):
    hits = []
    doc_span = [m for m in IPV4.finditer(line)]
    for m in doc_span:
        a, b, c, d = (int(m.group(i)) for i in (2, 3, 4, 5))
        if max(a, b, c, d) > 255:
            continue  # not an address (a parser test may use a deliberately invalid quad)
        if is_private(a, b, c):
            hits.append("address")
        elif strict and not is_documentation(a, b, c):
            hits.append("address")
        elif not is_documentation(a, b, c):
            window = line[max(0, m.start() - 60):m.end() + 60]
            if SEGMENT.search(window):
                hits.append("segment+address")
    for m in OCTETS.finditer(line):
        a, b, c, d = (int(m.group(i)) for i in (1, 2, 3, 4))
        if max(a, b, c, d) > 255:
            continue
        if is_private(a, b, c) or (strict and not is_documentation(a, b, c)):
            hits.append("address")
    for m in BRIDGE_TOKEN.finditer(line):
        if not vocab.bridge_ok(m.group(1) + m.group(2)):
            hits.append("bridge")
    for m in BRIDGE_ASSIGNED.finditer(line):
        if not vocab.bridge_ok(m.group(1)):
            hits.append("bridge")
    for pat in ID_CONTEXTS:
        for m in pat.finditer(line):
            if m.group(1) not in vocab.ids:
                hits.append("ct-vm-id")
    for m in NODE.finditer(line):
        if m.group(1).lower() not in NODES:
            hits.append("node")
    for m in ROOT_AT.finditer(line):
        if m.group(1).lower() not in NODES:
            hits.append("node")
    for m in HOSTNAME.finditer(line):
        if m.group(1).lower() not in HOSTNAMES:
            hits.append("hostname")
    for m in SSH_USER.finditer(line):
        if m.group(1).lower() not in USERS:
            hits.append("user")
    if strict:
        for m in VLAN_NUMBER.finditer(line):
            if m.group(1) not in vocab.vlans:
                hits.append("vlan")
    for m in HOME.finditer(line):
        if m.group(1) not in PLACEHOLDER_USERS and len(m.group(1)) > 1:
            hits.append("home")
    return hits


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--list", action="store_true", help="print `file:line [class]` for every hit")
    args = ap.parse_args()
    vocab = Vocabulary()
    files = [f for f in subprocess.run(["git", "ls-files"], capture_output=True, text=True, check=True).stdout.split("\n") if f]
    me = os.path.relpath(os.path.abspath(__file__))
    total = collections.Counter()
    per_file = collections.Counter()
    for path in files:
        if path == me:
            continue
        try:
            with open(path, encoding="utf-8", errors="replace") as fh:
                text = fh.read()
        except OSError:
            continue
        strict = path in FLOOR_FILES or path.startswith(FLOOR_DIRS)
        for no, line in enumerate(text.split("\n"), 1):
            for hit in scan_line(line, vocab, strict):
                total[hit] += 1
                per_file[path] += 1
                if args.list:
                    print(f"{path}:{no} [{hit}]")
    classes = ["address", "bridge", "vlan", "ct-vm-id", "node", "hostname", "user", "segment+address", "home"]
    print("exposure scan over", len(files) - 1, "tracked files (the scanner itself excluded); hits per class:")
    for c in classes:
        print(f"  {c:16} {total[c]}")
    print(f"  {'TOTAL':16} {sum(total.values())} in {len(per_file)} files")
    for path, n in per_file.most_common(25):
        print(f"    {n:4d}  {path}")
    return 0 if not total else 1


if __name__ == "__main__":
    sys.exit(main())
