# Running telos without any hosted service

Telos needs no account, no sign-in and no Webfold service. Everything it stores is local, and nothing it ships names a
hosted service as a default.

| Part | What it does by default | What you configure |
|---|---|---|
| Gate (`telos-hook gate`, `telos-gate-core`) | decides locally from the Cedar/Zen policy; the HTTP form listens on `127.0.0.1:8099` | a non-loopback `--listen` needs `--behind-tls-proxy`; policies via `--cedar` / `--zen`, otherwise the bundled permit-by-default bundle is used, loudly |
| Harness (`telos-harness`) | keyed per (task or session, repository), stored in local `iotadb-log` files outside the repository | nothing |
| Everything else | the crates that contain an HTTP client or connect are `telos-agent`, `telos-runtime` (the opencode transport and `decide`), `telos-gate-core` (the server), `telos-core` and `telos-policy` (the payment-shim); the other members contain none (grep for `reqwest`, `ureq`, `hyper`, `TcpStream::connect`) | what you point them at |
| Agent (`telos-agent`) | calls only the model provider you pick, with your key (`DEEPSEEK_API_KEY`, `OPENROUTER_API_KEY`, `OPENCODE_API_KEY`, `XIAOMI_API_KEY`, Google credentials) | the `gateway` provider needs `gateway_base_url` or `AI_GATEWAY_URL`; unset is a usage error, not a default endpoint |
| Telemetry, analytics, crash reporting | none | none |

Any OpenAI-compatible endpoint works through the same provider table; set its base URL and key. A local model server on
`127.0.0.1` needs no key.

## How this is checked

`publish-gate hosts .` (from `webfold-ai/peregrine-agent`, `crates/publish-gate`) with `.publish-gate/hosts.deny` finds no
webfold, twn, zeron, WorkOS, Codync, PostHog or retired-org host in shipped source (0 findings on this change).
`publish-gate secrets .` finds 0 outside the three allow-listed groups in `.publish-gate/secrets.allow`, each with a reason.
The gate is a deny-list check, not proof that no other host is contacted; the providers above are third parties you choose.

## What is not standalone yet

- `margin/` (an autonomous trading operator with its own workspace and lock) and `headroom/` are separate products carried
  in this repository. They are not part of the telos graph, were not audited for self-hosting here, and are candidates to
  move out before publication. `margin/services/research-agent` no longer has a built-in tracker URL; set
  `OPERATELY_API_BASE` to use its tracker scenario.
- Some dependencies are fetched from private `webfold-ai` repositories (`iotadb`, `modelfold`) until those are published.
