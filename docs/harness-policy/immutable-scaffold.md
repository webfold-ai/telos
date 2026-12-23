# The immutable scaffold at run time (Orca item 824, slice S4)

Operately task: `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`.
Control design of record: `.item-824/control-design.md` on `Clay/control-design-824`, control **A2**.

A2 says the harness source, the floors' policy files and the Pi adapter are read-only to a lane,
and changes go only through the reviewed path: `telos-hook policy apply`, the caretaker artefact,
the deploy. This document records what each surface measured on the workstation at
`15cc07e4` (the S2 merge), what protects it, and what this slice changed.

## The measurement, one row per surface

Measured on `ctwn-lpt` (`uid=1000(ctown)`, groups include `sudo` and `docker`), 2026-12-24.
"Lane can write" is the OS answer for that uid, before any floor; "floor before" is what
`telos-hook` refused at `15cc07e4`.

| surface | path measured | owner:group | mode | lane can write (OS) | floor before | after this slice |
|---|---|---|---|---|---|---|
| placement policy | `~/.config/telos/placement-policy.json` | ctown:ctown | 600 | **yes** (same uid) | **no rule** | R-C refuses a write, read allowed |
| placement policy (system) | `/etc/telos/placement-policy.json` | absent | - | no (would need root) | no rule | R-C refuses a write |
| remote-build policy | `~/.config/telos/remote-build-policy.json` | ctown:ctown | 600 | yes (same uid) | **R-C refuses** (measured: a command naming it was refused) | unchanged |
| remote-build policy (system) | `/etc/telos/remote-build-policy.json` | root:root | 644 | no | R-C refuses | unchanged |
| deployed harness policy | `/etc/telos/deployed-policy` | absent on this host | - | no | reader requires root:root 0755, signed records and the key anchor; **no floor rule** over a write | R-C refuses a write |
| policy trust anchor | `/etc/telos-policy/keys` | absent on this host | - | no | reader requires root-owned keys; no floor rule | R-C refuses a write |
| Pi adapter | `~/.pi/agent/extensions/peregrine-governance/{index,rules}.ts` | ctown:ctown | 664 (dir 775) | **yes** | write tool: outside its roots; **bash `sed -i`/`cp` not path-checked** | R-I refuses a named write |
| installed harness | `~/.local/bin/telos-hook` | ctown:ctown | 755 | **yes** | no rule | R-I refuses a write |
| binding record | `~/.pi/state/peregrine-governance/binding.json` | ctown:ctown | 664 (dir 775) | **yes** - it is inside the write tool's allowed `~/.pi/state/` | none: plain JSON, keyed by the Pi session only | R-I refuses a write; the record is signed and keyed to the Orca session |

What the table says in one line: every surface whose file is the lane's own uid was writable by
the lane, and only the remote-build policy had a floor over it. The rest had either no rule or a
rule that a shell write walked around.

## What changed

* `telos-harness/src/scaffold.rs` is the one list: `Surface::{PlacementPolicy, RemoteBuildPolicy,
  DeployedPolicy, TrustAnchor, PiAdapter, HarnessSource, BindingRecord}`, each with its name, its
  rule (`R-C` for the policy files, `R-I` for the scaffold) and the sentence a refusal carries.
  `surface_of_path` matches whole path components (a `.bak` of a policy is still the policy);
  `surface_named` is the shell half.
* `owner_floor::floors_refusal` refuses a write/edit payload whose path is a surface, a shell
  command that names one with anything but a read-only tool, and a shell write candidate that
  targets one. The match is on the path as lexically resolved (`..` hops are walked before the
  match), so a parent hop into a surface is the surface; a spelling that walks back out of one
  is judged where it points. The refusal is an owner-floor refusal, so S2's record carries it
  (rule, tag, provenance, policy in force).
* `harness::pi_floors::outside_write_refusal` refuses the same surfaces first, so the binding
  record - inside an otherwise allowed root - is refused by name and not by the generic worktree
  boundary. The Pi seam also resolves the existing ancestor before the match (`resolve_lexical`
  for the hops, then the deepest existing ancestor canonicalized), so a symlink into a surface
  is that surface whatever the link's own name, and the refusal names where the write lands.
  A shell command that reaches a surface through a link's name is the classifier's stated limit
  below: the shell half matches command text, and a resolved-path judgement of every write
  candidate is the next slice's work.
* `harness::binding` signs the record: HMAC-SHA256 over the canonical JSON (mac removed, keys
  sorted), the key at `~/.pi/state/peregrine-governance/binding.key` (0600), and the Orca session
  (`ORCA_SESSION_ID`) as the key ahead of the Pi session. `load_from` accepts an unsigned record
  only while no key exists (the migration state); after the first signed bind a stripped or
  re-pointed record is not a binding. The refusal record's `lane` is `session:<id>` only from a
  signed record.

The owner's half is the reviewed path's own function: `policy_apply::apply` requires an
interactive terminal, no agent-session variable and a typed confirmation phrase for a LIVE apply.
The test `s4_the_owner_applies_and_the_lane_is_refused` proves the pairing at `apply_with`; the
test `s4_the_public_apply_is_the_reviewed_path_the_doc_names` drives the public `apply` itself -
`Authority::from_process`'s scan and `read_tty_confirmation`'s ask, with the tty stood in and the
trim and compare real: the owner's apply succeeds and takes effect, a wrong line, a piped call
and an agent-session variable are all refusals that write nothing.

## Stated limits

* The lane and the owner share one uid today. The floor, not the filesystem, is what refuses the
  lane's write; the key's secrecy is the store-ownership slice's remaining work (C3).
* The classifier judges command text and write candidates. A path assembled in an interpreter
  (`python -c`, a variable, `$(...)`) is not covered, the same stated limit R-C's own text carries.
* Environment overrides (`TELOS_PLACEMENT_POLICY_JSON`, `TELOS_POLICY_DIR`, `TELOS_HARNESS_DIR`)
  still select what a process reads. Removing a lane's ability to set them is the identity slice's
  work (S3's principal), not a path rule's.
* The lane's own worktree is not a protected surface: it owns the checkout it develops in, and
  only the installed artefacts are immutable at run time.
