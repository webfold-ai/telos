# Deploying telos-bridge

The bridge is a `systemd --user` unit on the workstation. It is the only
listener: HTTPS on the workstation's NetBird address, a bearer token from a
0400 slot, and a Cedar allowlist per MCP tool. It never runs unauthenticated.

## 1. Install the binary and unit

```sh
install -m 0755 telos-bridge ~/.local/bin/telos-bridge
install -m 0644 telos-bridge.service ~/.config/systemd/user/telos-bridge.service
install -m 0600 bridge.conf.example ~/.config/telos-bridge/bridge.conf   # edit the values
systemctl --user daemon-reload
```

The address in `TELOS_BRIDGE_LISTEN` is the host's own NetBird address
(`ip -brief addr show wt0`); the brief's `100.85.87.213` measured as a
different machine (`liam@…`), so the value is read, never assumed.

## 2. The token slot (enrollment)

The token is minted once by the owner, in a terminal, and never by an agent:

```sh
mkdir -p -m 0700 ~/.local/state/telos-bridge
( umask 077; openssl rand -hex 32 > ~/.local/state/telos-bridge/token )
chmod 0400 ~/.local/state/telos-bridge/token
```

The same value is installed on the 0sec side as the varlock secret
`TELOS_BRIDGE_TOKEN` (never in a file, a message or a log). The bridge reads the
slot once at startup and holds it in memory.

Refused at startup, naming the path and never the value: a missing slot, a
non-regular file, an owner other than the service uid, any group/other bit, a
token shorter than 32 characters, whitespace or control characters.

## 3. TLS

The bridge terminates TLS itself (no reverse proxy is installed on the
workstation). It needs a leaf certificate for the NetBird address (or a DNS
name that resolves to it) from the estate CA in
`peregrine-sre/infra/pki`, plus its key, both 0400/0600 under
`~/.local/state/telos-bridge/tls/`. No certificate, no listener off the
loopback.

## 4. Memory backend

`telos-mcp` is spawned on the first memory call; it reads
`IOTADB_MEMORY_URL` and `IOTADB_MEMORY_KEY_FILE` from `bridge.conf`. Both are
absolute: systemd does not expand `%h` or `$HOME` in an `EnvironmentFile`, so
the key-file path is written out (and the key itself stays in its own 0600
file).

## 5. Start and verify

```sh
systemctl --user enable --now telos-bridge.service
journalctl --user -u telos-bridge -n 20 --no-pager
curl --cacert <the estate root> https://<netbird-address>:8766/healthz   # {"status":"ok"}
```

A `POST /mcp` without a token is `401`; with the token,
`{"jsonrpc":"2.0","id":1,"method":"tools/list"}` lists exactly the five tools
(`memory_recall`, `memory_record`, `policy_check`, `receipt_list`,
`orca_status`).

## 5b. Discovery (dialkey on wf-meshd)

The 0sec console must not hardcode the workstation's NetBird address. The
bridge publishes `_telos-bridge._mcp` under a shared dialkey on wf-meshd
(`10.7.46.25:6881`); the console's launcher resolves the same name with
`meshctl` (`webfold-ai/transport src/bin/meshctl.rs`). The dialkey is a 0400
slot at `~/.local/state/telos-bridge/dialkey`, delivered from OpenBao's
`telos-bridge` AppRole - never copied by hand.

```sh
install -m 0755 telos-bridge/deploy/mesh-publish.sh ~/.local/bin/telos-mesh-publish
# after the bridge is up (the unit's optional ExecStartPost does this):
~/.local/bin/telos-mesh-publish ~/.local/state/telos-bridge/dialkey "$TELOS_BRIDGE_LISTEN" "$MESH_RELAY"
```

The publisher's z-base-32 public key must be on the mesh relay's publisher
allowlist. A failed publish is logged and does not stop the bridge; the record
then simply does not resolve and the console omits the server (fail closed).

## 6. Rotation and revocation

Write the new slot, `systemctl --user restart telos-bridge`, then update the
varlock secret on the 0sec side. The old token stops working at the restart.
Revocation is the same with an empty/absent slot: the bridge then refuses to
start.

## 7. What the bridge can touch

Memory through `telos-mcp`, its own receipt log, and the read-only
`orca status`. There is no shell, no caller-chosen argv, and no Orca mutation.
`memory_record` is the only writing tool and it has its own Cedar permit.
