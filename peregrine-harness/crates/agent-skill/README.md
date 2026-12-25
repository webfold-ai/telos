# agent-skill

agent-skill routing/adapter crate — split out of `syndesi` and used by
every Peregrine agent that needs to invoke a third-party skill (browser,
canvas, IDE, terminal, etc.) without depending on the skill's host
process.

## What it is

When a Peregrine agent wants to "open a browser tab", "send a keypress", or
"draw a sticky note", it goes through `agent-skill`. The crate exposes a
uniform `Skill` trait and a registry; the implementations live as separate
crates (one per skill host) and the registry looks them up by name.

This keeps `syndesi` and `peregrine-coding-agent` agnostic to which skills
are present: they ask the registry for `Skill::for_name("browser")` and
either get back a browser skill or a `NotInstalled` error.

## What lives here

| Surface | Path |
|---|---|
| Crate | `src/lib.rs` |
| Skill trait | `src/skill.rs` |
| Registry | `src/registry.rs` |
| Examples | `examples/` |
| Tests | `tests/` |

## Build

```sh
cargo build --release
```

## Use

```rust
use agent_skill::Registry;

let reg = Registry::from_env()?;
let browser: &dyn agent_skill::Skill = reg.lookup("browser")?;
browser.invoke("open", &["https://example.com"])?;
```

## See also

- The `peregrine` CLI and the agent daemon in this repository are the consumers of this crate.

## License

SPDX: `Apache-2.0`. Peregrine substrate (fold-extracted).
