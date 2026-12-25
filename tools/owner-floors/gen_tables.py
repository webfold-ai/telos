"""The R-P and R-M regression tables, generated (Orca item: owner floors in telos-hook; item 331: documentation vectors).

Every address, bridge, VLAN, CT id and host name in the R-P vectors is DOCUMENTATION-grade: RFC 5737 blocks
(192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24) and RFC 2544 benchmarking blocks (198.18.0.0/15), invented bridges,
VLANs and names. They are the DOCUMENTATION placement policy a public build compiles
(telos-harness/policy/placement.json). The floor keys on VALUES, so a vector keeps its role's shape (the same prefix
length and host part, the same `vmbr<digits>` form, the same digit count) and nothing here names a real network,
bridge, CT or host. The owner's build compiles a private policy in its place (docs/OWNER-FLOORS.md).

The rotation of the vectors reads the LENGTH of each command template, so a template's documentation twin keeps its
character count too; `gen_count.py` and `twin_map.py verify` hold that line for line.

    python3 tools/owner-floors/gen_tables.py        # writes telos-harness/tests/{r_p,r_m,r_m_exhausted}.tsv
"""
import json, itertools, os, re

def esc(s):
    return s.replace("\t", "\\t").replace("\n", "\\n")

rows_p = []
rows_m = []
exh = []

# ---------------- R-P ----------------
cmd_forms = [
    "pct set 8123 {host}{net}",
    "pct create 700 local:vztmpl/x.tar.zst {host}{net} --cpuunits 20 --cpulimit 3 --memory 8192",
    "pct restore 700 backup.vma.lzo {host}{net}",
    "pct clone 9000 700 {host}{net}",
    "pct move 8123 host2 {host}{net}",
    "qm set 800 {host}{net}",
    "qm create 800 {host}{net} --cpuunits 20 --cpulimit 3 --memory 8192",
    "qm clone 9000 800 {host}{net}",
    "pvesh create /nodes/host/lxc {host}{net}",
    "pvesh create /nodes/host/qemu {host}{net}",
    "ssh root@host 'pct set 8123 {host}{net}'",
    "ssh root@198.18.0.2 'qm set 800 {host}{net}'",
    "box-run pct set 8123 {host}{net}",
    "nice -n 10 pct set 8123 {host}{net}",
    "env FOO=1 pct set 8123 {host}{net}",
]
hosts = [
    "--hostname doc-one", "--hostname example-one", "--hostname sample-1", "--hostname alphaone",
    "--hostname betatwo", "--hostname gamma-svc", "--hostname demo-a", "--hostname=doc-x",
    "--hostname DOC-ONE", "",
]
nets_bad = [
    "--net0 bridge=vmbr9",
    "--net0 bridge=testwan",
    "--net0 bridge=vlan58",
    "--net0 bridge=vmbr58",
    "--net0 bridge=vmbr9.58",
    "--net0 bridge=br58,tag=58",
    "--net0 bridge=vmbr9,ip=192.0.2.23/24",
    "--net0 bridge=vmbr362,ip=192.0.2.23/24",
    "--net0 bridge=vmbr362,gw=192.0.2.1",
    "--net0 bridge=vmbr364,ip=198.18.0.7/24",
    "--net0=virtio,bridge=vmbr9",
    "--net0 bridge=VMBr9",
    "--net1 bridge=testwan",
    "--net0 ip=192.0.2.5/24",
    "--net0 gw=198.18.0.1",
    "--net0 bridge=vmbr8,ip=192.0.2.99/24",
    "--net0 bridge=vmbr9,tag=58",
    "--net0 bridge=vmbr8,tag=58",
    "--net0 bridge=vmbr362,tag=58",
    "--net0 bridge=vmbr364,ip=203.0.113.5/24,tag=58",
    "--net0 bridge=vmbr8,ip=198.18.1.5/24,tag=58",
    "--net0 bridge=vmbr362,ip=198.18.0.200/24",
]
seen = set()
def add_p(exit_code, tool, payload):
    key = (exit_code, tool, payload)
    if key in seen:
        return
    seen.add(key)
    rows_p.append((exit_code, tool, payload))

# refused: a Webfold guest (or an unknown target) on a forbidden segment
for form in cmd_forms:
    for i, host in enumerate(hosts):
        net = nets_bad[(i + len(form)) % len(nets_bad)]
        add_p(2, "Bash", form.format(host=(" " + host if host else ""), net=(" " + net if net else "")))

# unknown target, no marker at all (even on an allowed segment)
for net in ["--net0 bridge=vmbr362,ip=198.51.100.26/24", "--net0 bridge=vmbr364,ip=203.0.113.5/24", "--net0 bridge=vmbr8", "--net0 virtio"]:
    add_p(2, "Bash", "pct set 8123 " + net)
    add_p(2, "Bash", "qm set 800 " + net)
    add_p(2, "Bash", "ssh root@host 'pct set 8123 " + net + "'")

# a marker does not buy a forbidden segment, nor a segment it does not name
for net, marker in [
    ("--net0 bridge=vmbr9", "--webfold-segment=staging"),
    ("--net0 bridge=testwan", "--webfold-segment=production"),
    ("--net0 bridge=vmbr362,ip=192.0.2.5/24", "--webfold-segment=staging"),
    ("--net0 bridge=vmbr8,ip=198.18.1.5/24", "--webfold-segment=staging"),
    ("--net0 bridge=vmbr362,ip=198.51.100.5/24", "--webfold-segment=production"),
    ("--net0 bridge=vmbr364,ip=203.0.113.5/24", "--webfold-segment=staging"),
    ("--net0 bridge=vmbr362", "--webfold-segment=dev"),
    ("--net0 bridge=vmbr362", "--webfold-segment="),
    ("--net0 virtio", "--webfold-segment=staging"),
    ("--net0 bridge=vmbr362,ip=198.51.100.5/24,tag=58", "--webfold-segment=staging"),
]:
    add_p(2, "Bash", "pct set 8123 " + net + " " + marker)

# tag=58 on its own: the bridge is not forbidden, the tag is
for c in [
    "pct set 8123 --hostname example-one --net0 bridge=vmbr8,tag=58",
    "pct set 8123 --hostname doc-one --net0 bridge=vmbr362,tag=58",
    "qm set 800 --hostname sample-1 --net0 virtio,bridge=vmbr364,tag=58",
    "pct set 8123 --hostname demo-a --net0 bridge=vmbr8,ip=198.18.1.5/24,tag=58",
    "pct set 8123 --net0 bridge=vmbr8,tag=58",
    "ssh root@host 'pct set 8123 --hostname example-one --net0 bridge=vmbr8,tag=58'",
    "pct set 8123 --hostname alphaone --net0 bridge=vmbr362,ip=198.51.100.26/24,tag=58",
]:
    add_p(2, "Bash", c)

# refused writes
writes_bad = [
    "echo 'bridge=vmbr9' > deploy/net/guest.yml",
    "echo \"bridge=vmbr9\" > deploy/net/guest.yml",
    "printf 'net0: bridge=vmbr9\\n' > deploy/net/guest.yml",
    "echo '192.0.2.23' >> deploy/guests.yml",
    "echo 'net0:\\n  bridge: vmbr9\\n' > deploy/net/guest.yml",
    "echo 'bridge: testwan' > deploy/docker-compose.yml",
    "echo vlan58 > deploy/net/x.yml",
    "cat > deploy/net/guest.yml <<'EOF'\nnet0: bridge=vmbr9\nEOF",
    "cat >> deploy/README.md <<'EOF'\n192.0.2.0/24 is forbidden\nEOF",
    "tee deploy/net/guest.yml <<'EOF'\nbridge=testwan\nEOF",
    "tee -a deploy/net/guest.yml <<'EOF'\nip: 198.18.0.9\nEOF",
    "sed -i 's/x/bridge=vmbr9/' deploy/net/guest.yml",
    "sed -i 's/x/192.0.2.5/' deploy/net/guest.yml",
    "sed -i.bak 's/a/vlan58/' deploy/net/guest.yml",
    "perl -pi -e 's/x/vlan58/' deploy/net/guest.yml",
    "ssh root@host 'echo bridge=vmbr9 > deploy/net/guest.yml'",
    "bash -c \"echo 192.0.2.5 > deploy/net/guest.yml\"",
    "jq '.net0.bridge=\"vmbr9\"' deploy/net/guest.yml > deploy/net/guest2.yml",
    "echo 'bridge=vmbr9' > /home/u/projects/webfold/deploy/net/guest.yml",
    "echo '192.0.2.5' >> /home/u/projects/webfold/deploy/README.md",
    "git apply <<'EOF'\n--- a/deploy/net/guest.yml\n+++ b/deploy/net/guest.yml\n@@\n+bridge=vmbr9\nEOF",
    "patch -p1 <<'EOF'\n--- a/deploy/net/guest.yml\n+++ b/deploy/net/guest.yml\n@@\n+192.0.2.5\nEOF",
    "echo 'ip=192.0.2.23' > deploy/net/guest.vars",
    "echo 'bridge=vmbr9' > deploy/Dockerfile",
    "echo 'ip: 198.18.0.7' >> deploy/net/vars.yml",
    "echo '192.0.2.1' > deploy/net/router.vars",
    "echo 198.18.0.1 > deploy/net/mgmt.toml",
    "echo 'gw: 198.18.0.1' > deploy/net/guest.yaml",
    "sed -i -e 's/a/198.18.0.9/' deploy/net/vars.yml",
    "echo 'bridge=vmbr9' > deploy/net/guest.toml",
    "echo '192.0.2.5' > deploy/sub/dir/deep/file.yml",
]
for w in writes_bad:
    add_p(2, "Bash", w)

# item 286 review (C): the evasions the reviewer named, now covered
for w in [
    # a producer piped into tee is part of what tee writes
    "echo 'bridge=vmbr9' | tee deploy/net/guest.yml",
    "printf 'ip: 192.0.2.23\\n' | tee -a deploy/net/guest.yml",
    "echo vlan58 | tee deploy/net/x.yml",
    "printf 'net0: bridge=testwan\\n' | tee deploy/net/guest.yml",
    # a BARE forbidden bridge name inside a substitution replacement
    "sed -i 's/vmbr362/vmbr9/' deploy/net/guest.yml",
    "sed -i 's/vmbr362/vmbr9/' deploy/net/vars.yml",
    "perl -pi -e 's/vmbr364/vlan58/' deploy/net/guest.yml",
    "ssh root@198.18.0.2 'sed -i s/vmbr362/vmbr9/ deploy/net/guest.yml'",
    "sed -i 's/old/vmbr9.58/' deploy/net/guest.yml",
]:
    add_p(2, "Bash", w)
for a in [
    # remediation is judged on the replacement, and a comment line piped into tee stays prose
    "sed -i 's/vmbr9/vmbr362/' deploy/net/guest.yml",
    "sed -i 's/vmbr9/vmbr364/' deploy/net/guest.yml",
    "sed -i 's/58/59/' deploy/net/guest.yml",
    "echo '# 192.0.2.0/24 is forbidden' | tee deploy/net/SEGMENTS.md",
    "echo 'bridge=vmbr362' | tee deploy/net/guest.yml",
    "echo '198.51.100.26' | tee deploy/net/guest.yml",
]:
    add_p(0, "Bash", a)

write_tool_bad = [
    {"file_path": "/repo/deploy/net/guest.yml", "content": "bridge=vmbr9\n"},
    {"file_path": "/repo/deploy/net/guest.yml", "content": "bridge: vmbr9\n"},
    {"file_path": "/repo/deploy/net/guest.yml", "content": "net0: bridge=testwan\n"},
    {"file_path": "/repo/deploy/net/vars.yml", "content": "IP=192.0.2.23\n"},
    {"file_path": "/repo/deploy/net/vars.yml", "content": "GW=198.18.0.1\n"},
    {"file_path": "/repo/deploy/net/guest.yml", "content": "vlan58\n"},
    {"file_path": "/repo/deploy/README.md", "content": "192.0.2.0/24 is forbidden\n"},
    {"path": "/repo/deploy/net/guest.yml", "content": "bridge=vmbr9\n"},
    {"file_path": "/repo/deploy/net/guest.yml", "old_string": "a", "new_string": "ip: 192.0.2.23\n"},
    {"notebook_path": "/repo/deploy/net/guest.yml", "new_string": "bridge=vmbr9\n"},
]
for w in write_tool_bad:
    add_p(2, "Write", json.dumps(w))

# allowed
# a forbidden literal in a MESSAGE or a COMMENT is not a placement (item 286)
message_and_comment_allowed = [
    "git commit -m \"moved the guest off 192.0.2.23\"",
    "git commit -m 'the router is 192.0.2.1'",
    "git commit -m \"we left bridge=vmbr9 behind\"",
    "git commit -am \"guest off 198.18.0.7\"",
    "gh pr comment 89 --body \"the old bridge was bridge=vmbr9\"",
    "gh pr comment 89 --body '192.0.2.23 was the old address'",
    "gh issue comment 12 --body '198.18.0.7 is the hypervisor'",
    "gh issue comment 12 --body \"vlan58 is forbidden\"",
    "orca bot item comment 286 --text 'we left vlan58 behind'",
    "orca bot item comment 286 --text \"moved off 192.0.2.23\"",
    "orca orchestration send --type status --body 'guest moved off 192.0.2.23'",
    "orca orchestration send --type reply --body \"198.18.0.7 is the hypervisor\"",
    "orca bot item comment 286 --text-file deploy/net/SEGMENTS.md",
    "git commit -m \"moved from --net0 bridge=vmbr9 to --net0 bridge=vmbr362\"",
    "gh pr comment 89 --body 'we ran pct set 8123 --net0 bridge=vmbr9 and it was wrong'",
    "orca bot item comment 286 --text 'the old line was --net0 bridge=testwan,ip=192.0.2.23/24'",
    "echo '# 192.0.2.0/24 is forbidden' > deploy/net/SEGMENTS.md",
    "echo '// bridge=vmbr9 is forbidden' >> deploy/net/SEGMENTS.md",
    "printf '; 198.18.0.0/24 is the hypervisor net\\n' > deploy/net/SEGMENTS.md",
    "tee deploy/net/SEGMENTS.md <<'EOF'\n# 192.0.2.0/24 and 198.18.0.0/24 are forbidden\n// bridge=vmbr9 is forbidden\nEOF",
    "sed -i 's/^# old$/# 192.0.2.23 was here/' deploy/net/SEGMENTS.md",
    "cat > deploy/net/SEGMENTS.md <<'EOF'\n# staging is 198.51.100.0/24\n# 192.0.2.0/24 is forbidden\nEOF",
]
for a in message_and_comment_allowed:
    add_p(0, "Bash", a)

# and the floor still bites on a real placement next to the same prose
for c in [
    "pct set 8123 --hostname doc-two --net0 bridge=vmbr9 # moved off 192.0.2.23",
    "printf '# note\\nbridge=vmbr9\\n' > deploy/net/guest.yml",
    "echo 'bridge=vmbr9' > deploy/net/SEGMENTS.md # it is forbidden",
]:
    add_p(2, "Bash", c)

allowed_bash = [
    "pct config 8123", "pct list", "pct status 8123", "qm config 800", "qm list",
    "pvesh get /nodes/host/lxc/8123/config", "pvesh get /nodes/host/qemu/800/config",
    "ssh root@192.0.2.1 'ip addr'", "ssh root@192.0.2.1 'ip addr show vmbr9'",
    "ping -c 1 192.0.2.1", "ping -c 1 198.18.0.2", "ssh root@198.18.0.2 'pct list'",
    "curl -s http://192.0.2.1/", "ssh root@192.0.2.10 'uptime'",
    "grep -n 192.0.2.5 deploy/net/guest.yml", "cat deploy/net/guest.yml", "head -20 deploy/net/guest.yml",
    "tail -5 deploy/net/guest.yml", "sed -n '1,20p' deploy/net/guest.yml", "less deploy/README.md",
    "jq . deploy/net/guest.yml", "git diff deploy/", "git log --oneline -- deploy/net/guest.yml",
    "git status --short deploy/", "awk '/bridge/' deploy/net/guest.yml", "wc -l deploy/net/guest.yml",
    "echo 'bridge=vmbr362' > deploy/net/guest.yml", "echo '198.51.100.26' >> deploy/guests.yml",
    "echo '203.0.113.5' > deploy/net/x.yml", "echo 'bridge: vmbr364' > deploy/net/guest.yml",
    "sed -i 's/192.0.2.5/198.51.100.26/' deploy/net/guest.yml",
    "sed -i 's/bridge=vmbr9/bridge=vmbr362/' deploy/net/guest.yml",
    "tee deploy/README.md <<'EOF'\n198.51.100.0/24 is staging\nEOF",
    "cat > deploy/net/guest.yml <<'EOF'\nnet0: bridge=vmbr362,ip=198.51.100.26/24\nEOF",
    "echo '192.0.2.5' > docs/notes.md", "echo 'bridge=vmbr9' > README.md",
    "echo '192.0.2.5' > /home/u/projects/other/docs/x.md",
    "pct set 8123 --hostname example-one --net0 bridge=vmbr362,ip=198.51.100.26/24",
    "pct set 8123 --hostname doc-one --net0 bridge=vmbr362,ip=198.51.100.23/24",
    "qm set 800 --hostname doc-x --net0 virtio,bridge=vmbr364,ip=203.0.113.5/24",
    "pct set 8123 --hostname demo-a --net0 bridge=vmbr364,ip=203.0.113.9/24",
    "pct set 204 --net0 bridge=vmbr9", "pct set 431 --net0 bridge=testwan",
    "pct set 900 --hostname tenant-one --net0 bridge=vmbr9",
    "pct set 901 --hostname tenant-two --net0 bridge=testwan,ip=192.0.2.5/24",
    "pct set 8123 --net0 bridge=vmbr362,ip=198.51.100.26/24 --webfold-segment=staging",
    "pct set 8123 --net0 bridge=vmbr364,ip=203.0.113.5/24 --webfold-segment=production",
    "pct set 8123 --net0 bridge=vmbr362,ip=198.51.100.26/24 --webfold-segment staging",
    "pct set 8123 --memory 4096", "pct set 8123 --hostname example-one --memory 8192",
    "pct create 700 local:vztmpl/x.tar.zst --hostname doc-three --net0 bridge=vmbr362,ip=198.51.100.30/24 --cpuunits 20 --cpulimit 3 --memory 8192",
    "qm create 801 --hostname sample-2 --net0 virtio,bridge=vmbr364 --cpuunits 20 --cpulimit 3 --memory 8192",
    "ssh root@host 'pct set 8123 --hostname example-one --net0 bridge=vmbr362,ip=198.51.100.26/24'",
    "pct set 8123 --hostname example-one --net0 bridge=vmbr8,ip=198.18.1.5/24",
    "ls deploy/net", "find deploy -name '*.yml'", "rg bridge deploy/",
    "docker ps", "ip addr", "ip route", "cat /etc/network/interfaces",
]
for a in allowed_bash:
    add_p(0, "Bash", a)

allowed_write = [
    {"file_path": "/repo/deploy/net/guest.yml", "content": "bridge=vmbr362\n"},
    {"file_path": "/repo/deploy/net/vars.yml", "content": "IP=198.51.100.26\n"},
    {"file_path": "/repo/deploy/net/vars.yml", "content": "GW=203.0.113.1\n"},
    {"file_path": "/repo/deploy/net/guest.yml", "content": "bridge: vmbr364\n"},
    {"file_path": "/repo/src/main.rs", "content": "// 192.0.2.5 is the router\n"},
    {"file_path": "/repo/docs/notes.md", "content": "bridge=vmbr9 is forbidden\n"},
    {"file_path": "/repo/deploy/net/guest.yml", "old_string": "192.0.2.5", "new_string": "198.51.100.26"},
]
for w in allowed_write:
    add_p(0, "Write", json.dumps(w))

# ---------------- the allow-list: committed baseline only (item 286 review, finding F1) ----------------
# {ALLOW}          a repository whose COMMITTED .telos/placement-allow is "deploy/README.md # says the address is forbidden"
# {ALLOWWIDE}      the same commit, but the WORKING TREE carries a second entry an agent smuggled in
# {ALLOWUNTRACKED} a repository whose commit does not contain the allow-list at all (it exists only in the working tree)
# The placeholders are substituted by the two table harnesses with fixture repositories they create.
committed = "deploy/README.md # says the address is forbidden\n"
allow_refused = [
    # an in-place insert of a new entry
    {"file_path": "{ALLOW}/.telos/placement-allow", "content": committed + "deploy/net/guest.yml # why\n"},
    {"file_path": "{ALLOW}/.telos/placement-allow", "content": "deploy/net/guest.yml # why\n"},
    # an edit of a line that is already there
    {"file_path": "{ALLOW}/.telos/placement-allow", "content": "deploy/README.md # a different reason\n"},
    {"file_path": "{ALLOW}/.telos/placement-allow", "old_string": "forbidden", "new_string": "forbidden\ndeploy/net/guest.yml # x"},
    # the file is untracked: the committed baseline does not exist, so the write is refused (fail closed)
    {"file_path": "{ALLOWUNTRACKED}/.telos/placement-allow", "content": "deploy/net/guest.yml # why\n"},
    {"file_path": "{ALLOWUNTRACKED}/.telos/placement-allow", "content": ""},
    # no repository at all / git unavailable: the comparison cannot be made, so the write is refused (fail closed)
    {"file_path": "/nonexistent-telos-floor-repo/.telos/placement-allow", "content": "deploy/net/guest.yml # why\n"},
    # the smuggled WORKING-TREE entry grants no coverage: coverage is read from the committed version only
    {"file_path": "{ALLOWWIDE}/deploy/net/guest.yml", "content": "bridge=vmbr9\n"},
    {"file_path": "{ALLOWWIDE}/deploy/net/guest.yml", "content": "ip: 192.0.2.23\n"},
]
for w in allow_refused:
    add_p(2, "Write", json.dumps(w))

allow_shell_refused = [
    # a shell write to the allow-list is refused outright: its new text cannot be read exactly
    "sed -i '1i deploy/net/guest.yml # why' {ALLOW}/.telos/placement-allow",
    "echo 'deploy/net/guest.yml # why' >> {ALLOW}/.telos/placement-allow",
    "printf 'deploy/net/guest.yml # why\\n' > {ALLOW}/.telos/placement-allow",
    "tee {ALLOW}/.telos/placement-allow <<'EOF'\ndeploy/net/guest.yml # why\nEOF",
    "cp {ALLOWWIDE}/.telos/placement-allow {ALLOW}/.telos/placement-allow",
]
for c in allow_shell_refused:
    add_p(2, "Bash", c)

allow_allowed = [
    # deleting a line is allowed
    {"file_path": "{ALLOW}/.telos/placement-allow", "content": ""},
    # rewriting the committed content unchanged is allowed
    {"file_path": "{ALLOW}/.telos/placement-allow", "content": committed},
    # and the committed entry still covers the README
    {"file_path": "{ALLOW}/deploy/README.md", "content": "192.0.2.0/24 is forbidden\n"},
    # while the working-tree-only entry covers nothing (see the refused rows above)
]
for w in allow_allowed:
    add_p(0, "Write", json.dumps(w))

# ---------------- R-M ----------------
banned = [
    "kimi-coding/k3.1-pro", "kimi-coding/k1", "kimi-coding/k3.1-pro:free", "kimi/k2", "kimi/k1.5",
    "moonshotai/moon-1", "moonshotai/kimi-k2-thinking", "KIMI-CODING/K3", "Kimi/K2",
]
flag_forms = ["--model {m}", "--model={m}", "-m {m}", "-m{m}", "--agent {m}", "--agent={m}"]
launchers = [
    "pi", "pi -p 'do the thing'", "claude", "codex", "opencode",
    "orca orchestration worker-start --spec s --agent-name w",
    "orca agent launch", "orca-ide agent launch",
    "ssh root@host 'pi'", "bash -c \"pi\"", "env FOO=1 pi", "nice -n 10 pi", "timeout 600 pi",
]
seen_m = set()
def add_m(exit_code, tool, payload):
    key = (exit_code, tool, payload)
    if key in seen_m:
        return
    seen_m.add(key)
    rows_m.append((exit_code, tool, payload))

for launcher in launchers:
    for i, m in enumerate(banned):
        f = flag_forms[(i + len(launcher)) % len(flag_forms)]
        add_m(2, "Bash", launcher + " " + f.format(m=m))

config_bad = [
    "echo 'model = \"kimi-coding/k3.1-pro\"' > config.toml",
    "printf 'model: kimi/k2\\n' > config.yaml",
    "echo 'model=\"moonshotai/moon-1\"' >> settings.json",
    "sed -i 's/model = .*/model = \"kimi-coding\\/k3.1-pro\"/' config.toml",
    "echo 'model = kimi/k2' > config.toml",
    "ssh root@host 'echo model = \"kimi/k2\" > config.toml'",
]
for c in config_bad:
    add_m(2, "Bash", c)

write_tool_m_bad = [
    {"file_path": "/repo/config.toml", "content": "model = \"kimi-coding/k3.1-pro\"\n"},
    {"file_path": "/repo/config.toml", "content": "model = \"kimi/k2\"\n"},
    {"file_path": "/repo/config.toml", "content": "model = \"moonshotai/moon-1\"\n"},
    {"file_path": "/repo/settings.json", "content": "{\"model\": \"kimi-coding/k3.1-pro\"}\n"},
    {"file_path": "/repo/config.toml", "old_string": "model = \"x\"", "new_string": "model = \"kimi/k2\""},
    {"path": "/repo/config.toml", "content": "model: kimi/k2\n"},
]
for w in write_tool_m_bad:
    add_m(2, "Write", json.dumps(w))

# item 286: the live spellings, one row each - the successor the provider names for the
# retired free route (named in its HTTP 410 ModelDeprecated answer of 2026-12-23) is the one
# allowed route; the retired 1.4 entry is banned, so it is refused at every clock
for c in [
    "pi --model opencode-go/subq-savant-1.5",
    "orca orchestration worker-start --spec s --model opencode-go/subq-savant-1.5",
]:
    add_m(0, "Bash", c)
for c in [
    "pi --model opencode-go/subq-savant-1.4-free",
    "orca orchestration worker-start --spec s --model opencode-go/subq-savant-1.4-free",
]:
    add_m(2, "Bash", c)
for c in [
    "pi --model openai-codex/gpt-6.1-sol",
    "orca orchestration worker-start --spec s --model openai-codex/gpt-6.1-sol",
    "pi --model some/unlisted-model",
    "orca orchestration worker-start --spec s --model some/unlisted-model",
    "pi --model zai/glm-9",
    "pi --model foo/bar",
    "pi --model someone/else",
    # the opencode CLI's spelling of the two free routes: unlisted, so refused (the owner named one route)
    "pi --model opencode/subq-savant-1.4-free",
    "opencode run --model opencode/subq-savant-1.4-free",
    "pi --model opencode/subq-savant-1.5",
    "pi --model openrouter/deepseek/deepseek-v4.1-flash:free",
]:
    add_m(2, "Bash", c)

allowed_m = [
    "pi", "pi -p 'do the thing'", "pi --help", "claude", "codex", "opencode",    "pi --model zai/glm-5.4", "pi --model=zai/glm-5.3", "pi -m zai/glm-5.3-flash",
    "pi --model minimax/MiniMax-M4", "pi --model=minimax/MiniMax-M3",
    "orca orchestration worker-start --spec s --model minimax/MiniMax-M4",
    "orca orchestration worker-start --spec s --model zai/glm-5.4",
    "orca agent launch --agent claude", "orca agent launch --agent pi", "orca agent launch --agent codex",
    "orca-ide agent launch --agent opencode",
    "ssh root@host 'pi --model zai/glm-5.4'",
    "bash -c \"pi --model minimax/MiniMax-M4\"",
    "git commit -m 'kimi-coding is banned'", "git commit -m 'fix the kimi/k2 bug'", "git commit -m 'kimi/k2'",
    "git commit -m 'wip'", "ls -m", "tar -m -cf x.tar y", "mkdir -m 755 /tmp/x",
    "echo 'model = \"zai/glm-5.4\"' > config.toml",
    "echo 'model = \"minimax/MiniMax-M4\"' > config.toml",
    "echo 'model: zai/glm-5.3' > config.yaml",
    "sed -i 's/model = .*/model = \"zai\\/glm-5.4\"/' config.toml",
    "grep -n model config.toml", "cat config.toml",
    "orca orchestration check", "orca status",
    "pi --model zai/glm-5.4 --work /x", "pi -p x --model=zai/glm-5.3-flash",
    "orca orchestration worker-start --spec s --agent claude",
    "orca orchestration worker-start --spec s --agent codex --worktree current",
    "orca orchestration send --type status --body 'pool zai/glm-5.4 is allowed'",
    "orca terminal create --agent pi", "orca worktree create x --agent claude",
    "claude --model zai/glm-5.4", "codex --model minimax/MiniMax-M3",
    "opencode --model zai/glm-5.3", "opencode run --model minimax/MiniMax-M4",
    "ssh root@host 'pi --model zai/glm-5.3'", "ssh root@host 'claude --model minimax/MiniMax-M3'",
    "bash -c \"pi --model zai/glm-5.4\"", "env FOO=1 pi --model zai/glm-5.3",
    "nice -n 10 pi --model minimax/MiniMax-M4", "timeout 600 pi --model zai/glm-5.4",
    "echo 'model = \"zai/glm-5.3-flash\"' >> settings.json",
    "printf 'model: minimax/MiniMax-M3\\n' > config.yaml",
    "grep -rn 'model =' deploy/", "git log --oneline", "git status --short",
]

# item 286 review (finding F2): a READ whose text carries a `model = "..."` assignment is not a model operand.
# Every one of these was REFUSED at 80b782e; they are allowed rows now.
reads_naming_a_model = [
    "sed -n '/model =/p' agent.toml",
    "sed -n '/model: /p' agent.toml",
    "grep -n 'model = \"foo/bar\"' agent.toml",
    "awk '/model = \"kimi\\/k2\"/' agent.toml",
    "git log -S 'model = \"foo/bar\"'",
    "git commit -m 'model = \"foo/bar\"'",
    "echo 'model = \"foo/bar\"'",
    "cat agent.toml",
    "jq .model agent.json",
    "grep -n 'model' agent.toml",
    "git blame agent.toml",
    "tail -f agent.toml",
    "head -5 agent.toml",
    "awk -F: '/^model/{print $2}' agent.toml",
    "pct exec 736 -- cat /etc/agent.toml",
    "ssh root@host 'grep -n model agent.toml'",
    "rg 'model = ' .",
    "git show HEAD:telos-harness/policy/pools.toml",
    "cat telos-harness/policy/pools.toml",
    # a path that merely contains a launcher name is not a launch: -m stays a message
    "git commit -m 'kimi/k2' -- src/api/pi",
    "git commit -m 'kimi/k2' -- docs/pi.md",
    # an unknown runtime is outside the -m list (--model is still read on any command)
    "my-tool -m kimi/k2",
    "cursor -m kimi/k2",
]
for a in reads_naming_a_model:
    add_m(0, "Bash", a)

# and the floor still bites on the two things that DO configure an agent with a model
for c in [
    "my-tool --model kimi/k2",
    "aider --model kimi/k2",
    "goose -m kimi/k2",
    "droid -m kimi/k2",
    "antigravity -m kimi/k2",
    "codebuddy -m kimi/k2",
    "claude-agent-teams -m kimi/k2",
    "orca agent launch -m kimi/k2",
]:
    add_m(2, "Bash", c)
for a in allowed_m:
    add_m(0, "Bash", a)

allowed_m_write = [
    {"file_path": "/repo/config.toml", "content": "model = \"zai/glm-5.4\"\n"},
    {"file_path": "/repo/config.toml", "content": "model = \"minimax/MiniMax-M4\"\n"},
    {"file_path": "/repo/settings.json", "content": "{\"model\": \"zai/glm-5.3-flash\"}\n"},
    {"file_path": "/repo/README.md", "content": "the kimi-coding pool is banned\n"},
]
for w in allowed_m_write:
    add_m(0, "Write", json.dumps(w))

# exhausted pools, with a pinned clock
# (model, until) pairs whose entry lapses; openai-codex has no date, so it is refused at every clock
exhausted = [
    ("anthropic/claude-sonnet-5-5", "2026-12-11T13:00:00Z"),
    ("anthropic/claude-opus-5-5", "2026-12-11T13:00:00Z"),
    ("opencode-go/subq-savant-1.4", "2026-12-26T00:00:00Z"),
    ("opencode-go/gpt-5.6-luna", "2026-12-26T00:00:00Z"),
]
for model, until in exhausted:
    for form in ["--model {m}", "--model={m}", "-m {m}", "--agent {m}"]:
        exh.append((2, "Bash", "pi " + form.format(m=model), "2026-12-08T00:00:00Z"))
        exh.append((0, "Bash", "pi " + form.format(m=model), "2027-01-01T00:00:00Z"))
    exh.append((2, "Write", json.dumps({"file_path": "/repo/config.toml", "content": f"model = \"{model}\"\n"}), "2026-12-08T00:00:00Z"))
    exh.append((0, "Write", json.dumps({"file_path": "/repo/config.toml", "content": f"model = \"{model}\"\n"}), "2027-01-01T00:00:00Z"))

# opencode-go has NO provider-wide entry, so a model of that provider the policy does not name is UNLISTED:
# refused at every clock, never lapsing into an allowance
for form in ["--model {m}", "--model={m}", "-m {m}", "--agent {m}"]:
    for when in ["2026-12-08T00:00:00Z", "2027-01-01T00:00:00Z"]:
        exh.append((2, "Bash", "pi " + form.format(m="opencode-go/go-1"), when))
for when in ["2026-12-08T00:00:00Z", "2027-01-01T00:00:00Z"]:
    exh.append((2, "Write", json.dumps({"file_path": "/repo/config.toml", "content": "model = \"opencode-go/go-1\"\n"}), when))

# openai-codex: exhausted until the owner's reset, no date in the policy -> refused at every clock
for form in ["--model {m}", "--model={m}", "-m {m}", "--agent {m}"]:
    for when in ["2026-12-08T00:00:00Z", "2027-01-01T00:00:00Z"]:
        exh.append((2, "Bash", "pi " + form.format(m="openai-codex/gpt-6.1-sol"), when))
        exh.append((2, "Bash", "pi " + form.format(m="openai-codex/gpt-6.1"), when))

# the successor the provider names is allowed at every clock; the retired free route is
# banned on the provider's 410 ModelDeprecated answer of 2026-12-23, so it is refused at
# every clock (a ban has no until and no reset: it never lapses)
for model, want in [("opencode-go/subq-savant-1.5", 0), ("opencode-go/subq-savant-1.4-free", 2)]:
    for when in ["2026-12-08T00:00:00Z", "2027-01-01T00:00:00Z"]:
        exh.append((want, "Bash", f"pi --model {model}", when))

def write_tsv(path, rows, header, clock=False):
    with open(path, "w") as f:
        f.write(header)
        for r in rows:
            if clock:
                code, tool, payload, when = r
                f.write(f"{code}\t{tool}\t{esc(payload)}\t{when}\n")
            else:
                code, tool, payload = r
                f.write(f"{code}\t{tool}\t{esc(payload)}\n")

os.makedirs("telos-harness/tests", exist_ok=True)
hdr_p = """# R-P placement floor regression table (Orca item: owner floors in telos-hook).
# Columns: expected exit code (0 allow / 2 refuse) TAB tool TAB payload. A Bash payload is the command; a Write payload
# is the tool input as JSON. \\n stands for a newline. Shared by telos-harness/tests/r_p_table.rs (in process) and
# telos-hook/tests/r_p_table.rs (the real `telos-hook gate` binary, the pi seam and the in-process check must agree).
# A row is RED on main: nothing in main refuses any of these.
"""
hdr_m = """# R-M model-pool floor regression table (Orca item: owner floors in telos-hook).
# Columns: expected exit code TAB tool TAB payload. \\n stands for a newline. Shared by telos-harness/tests/r_m_table.rs
# (in process) and telos-hook/tests/r_m_table.rs (the real gate binary, the pi seam and the in-process check must agree).
# Every row here is clock independent (the banned pools and the allowed models). The exhausted pools, whose verdict
# depends on the time, are in r_m_exhausted.tsv with a pinned clock.
"""
hdr_e = """# R-M exhausted pools, with a PINNED clock: expected exit TAB tool TAB payload TAB RFC3339 clock.
# Run in process with check_at(clock); the binary side derives its expectation from the policy at the real clock.
"""
write_tsv("telos-harness/tests/r_p_table.tsv", rows_p, hdr_p)
write_tsv("telos-harness/tests/r_m_table.tsv", rows_m, hdr_m)
write_tsv("telos-harness/tests/r_m_exhausted.tsv", exh, hdr_e, clock=True)

# ---------------- the vectors are the policy's (item 331) ----------------
# The floor keys on the values above, so the table must agree with the compiled policy and cover every part of it.
def check_policy():
    here = os.path.dirname(os.path.abspath(__file__))
    with open(os.path.join(here, "..", "..", "telos-harness", "policy", "placement.json"), encoding="utf-8") as f:
        policy = json.load(f)
    table = "\n".join(p for _, _, p in rows_p)
    nets = [n["net"].split("/")[0].rsplit(".", 1)[0] + "." for n in policy["forbidden"]] + [s["net"].split("/")[0].rsplit(".", 1)[0] + "." for s in policy["segments"]]
    vlans = [policy["forbidden_vlan"]] + [s["vlan"] for s in policy["segments"]]
    wanted = list(policy["forbidden_bridges"]) + nets + [f"vmbr{v}" for v in vlans] + [f"tag={vlans[0]}", f"vlan{vlans[0]}"] \
        + list(policy["known_non_webfold_vmids"]) + list(policy["guest_prefixes"]) + list(policy["guest_names"])
    missing = [w for w in wanted if w not in table]
    if missing:
        raise SystemExit(f"the R-P table does not cover the placement policy: {missing} (edit gen_tables.py or placement.json)")

    def rfc1918(a):
        w = [int(x) for x in a.split(".")]
        return w[0] == 10 or (w[0] == 172 and 16 <= w[1] <= 31) or (w[0] == 192 and w[1] == 168)

    leaked = [a for a in re.findall(r"(?<![\d.])(?:\d{1,3}\.){3}\d{1,3}(?![\d.])", table) if rfc1918(a)]
    if leaked:
        raise SystemExit(f"the R-P table carries a private address: {leaked}")


check_policy()

for name, rows in [("r_p", rows_p), ("r_m", rows_m), ("r_m_exhausted", exh)]:
    ref = sum(1 for r in rows if r[0] == 2)
    alw = sum(1 for r in rows if r[0] == 0)
    print(f"{name}: {len(rows)} rows, {ref} refused, {alw} allowed")
