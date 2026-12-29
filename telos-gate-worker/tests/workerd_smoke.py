#!/usr/bin/env python3
"""Run the actual Rust Wasm module, native gate binding, and workerd disk storage.

Only the policy implementation is a deliberate fixture; its transport, auth,
request/receipt validation and native file store are the production Rust code.
No Cloudflare credentials or external network requests are used.
"""
from __future__ import annotations
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
CORE = ROOT.parent / "telos-gate-core"
TOKEN = "test-worker-gate-token-0123456789"
TENANT = "123e4567-e89b-12d3-a456-426614174000"
OTHER = "223e4567-e89b-12d3-a456-426614174000"
POLICY_TOKEN = "test-policy-token-0123456789"
CASE = {
    "version": 1, "tool": "argocd_sync", "side_effect": "destructive",
    "integration": "argocd", "args_summary": '{"name":"api"}',
    "caller": "sre-mcp", "investigation_id": "inv_5f0c",
}


def port():
    with socket.socket() as connection:
        connection.bind(("127.0.0.1", 0))
        return connection.getsockname()[1]


def call(at, path, method="GET", data=None, token=TOKEN):
    body = None if data is None else (
        data if isinstance(data, bytes) else json.dumps(data).encode()
    )
    headers = {"content-type": "application/json"}
    if token is not None:
        headers["authorization"] = "Bearer " + token
    request = urllib.request.Request(
        f"http://127.0.0.1:{at}{path}", data=body, method=method, headers=headers,
    )
    try:
        response = urllib.request.urlopen(request, timeout=5)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        return response.status, json.loads(response.read() or b"null")


def await_ready(process, at, log):
    for _ in range(200):
        if process.poll() is not None:
            raise AssertionError(Path(log).read_text())
        try:
            if call(at, "/healthz", token=None)[0] == 200:
                return
        except (OSError, ValueError):
            pass
        time.sleep(0.05)
    raise AssertionError("local runtime did not become ready")


def stop(process):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=5)


def config(path, state, ports, policy_port):
    q = json.dumps
    shutil.copy2(ROOT / "worker.mjs", path.parent / "worker.mjs")
    shutil.copytree(ROOT / "dist", path.parent / "dist")
    wrapper = path.parent / "fixture.mjs"
    wrapper.write_text(
        'import app, { ReceiptLog } from "./worker.mjs";\n'
        'import { DurableObject } from "cloudflare:workers";\n'
        'export default app;\nexport { ReceiptLog };\n'
        'export class FailedReceipt extends DurableObject {\n'
        '  async fetch() { return new Response(null, {status: 500}); }\n}\n'
    )
    modules = [
        '(name = "fixture.mjs", esModule = embed "fixture.mjs")',
        '(name = "worker.mjs", esModule = embed "worker.mjs")',
    ]
    for file in sorted((ROOT / "dist/pkg").glob("*")):
        if file.suffix not in {".js", ".wasm"}:
            continue
        kind = "wasm" if file.suffix == ".wasm" else "esModule"
        modules.append(f'(name = {q("dist/pkg/" + file.name)}, {kind} = embed {q("dist/pkg/" + file.name)})')
    workers = []
    for name in ports:
        tenant = OTHER if name == "other-tenant" else TENANT
        cls = "FailedReceipt" if name == "failed-store" else "ReceiptLog"
        bindings = [
            f'(name = "TELOS_GATE_TOKEN", text = {q(TOKEN)})',
            f'(name = "TELOS_POLICY_TOKEN", text = {q(POLICY_TOKEN)})',
            f'(name = "TELOS_TENANT_ID", text = {q(tenant)})',
            '(name = "POLICY_TIMEOUT_MS", text = "300")',
            f'(name = "RECEIPTS", durableObjectNamespace = (className = {q(cls)}))',
        ]
        if name != "missing-policy":
            bindings.append('(name = "POLICY", service = "policy")')
        workers.append(
            f'(name = {q(name)}, worker = (compatibilityDate = "2026-12-15", '
            f'modules = [{", ".join(modules)}], bindings = [{", ".join(bindings)}], '
            f'durableObjectNamespaces = [(className = {q(cls)}, '
            f'uniqueKey = {q("telos-test-" + name)}, enableSql = true)], '
            'durableObjectStorage = (localDisk = "storage")))'
        )
    workers.extend([
        f'(name = "policy", external = (address = "127.0.0.1:{policy_port}", http = ()))',
        f'(name = "storage", disk = (path = {q(str(state))}, writable = true))',
    ])
    sockets = [f'(name = {q(name)}, address = "127.0.0.1:{number}", '
               f'http = (), service = {q(name)})' for name, number in ports.items()]
    path.write_text(
        '@0xa0cb1e68a0ec2b9b;\nusing Workerd = import "/workerd/workerd.capnp";\n'
        f'const config :Workerd.Config = (services = [{", ".join(workers)}], '
        f'sockets = [{", ".join(sockets)}]);\n'
    )


def main():
    workerd = os.environ.get("WORKERD") or shutil.which("workerd")
    if not workerd:
        workerd = str(ROOT / "node_modules/@cloudflare/workerd-linux-64/bin/workerd")
    if not Path(workerd).exists():
        raise SystemExit("Set WORKERD to a supported workerd binary")
    subprocess.run([os.environ.get("CARGO", "cargo"), "build", "--manifest-path",
                    str(CORE / "Cargo.toml"), "--example", "policy_fixture", "--locked"], check=True)
    fixture = CORE / "target/debug/examples/policy_fixture"
    results = []
    with tempfile.TemporaryDirectory(prefix="telos-workerd-") as directory:
        temporary = Path(directory)
        state = temporary / "state"
        state.mkdir()
        policy_port = port()
        ports = {name: port() for name in ("gate", "other-tenant", "failed-store", "missing-policy")}
        configuration = temporary / "config.capnp"
        config(configuration, state, ports, policy_port)
        source_log = temporary / "native-receipts.jsonl"
        native = runtime = None
        with (temporary / "native.log").open("w") as nlog, (temporary / "workerd.log").open("w") as wlog:
            try:
                native = subprocess.Popen([str(fixture), f"127.0.0.1:{policy_port}", str(source_log)],
                                          stdout=nlog, stderr=nlog)
                await_ready(native, policy_port, nlog.name)
                runtime = subprocess.Popen([workerd, "serve", str(configuration)], stdout=wlog, stderr=wlog)
                await_ready(runtime, ports["gate"], wlog.name)

                def check(name, expected, target="gate", path="/v1/gate", data=CASE, token=TOKEN, method="POST"):
                    status, body = call(ports[target], path, method, data, token)
                    assert status == expected, (name, status, body)
                    if status != 200:
                        assert "allow" not in json.dumps(body), (name, body)
                    results.append(name)
                    return body

                check("auth_before_malformed_body", 401, data=b"{", token=None)
                check("wrong_token_denied", 401, token="wrong")
                check("strict_wire_rejects_unknown_fields", 400, data={**CASE, "tenant": OTHER})
                check("invalid_utf8_matches_native_bad_request", 400, data=b"\xff")
                check("oversized_request_rejected", 413, data=b"x" * (64 * 1024 + 1))
                result = check("native_policy_allow_and_durable_receipt", 200)
                assert result["decision"] == "allow"
                receipt_id = result["receipt"]["id"]
                status, receipt = call(ports["gate"], "/v1/receipts/" + receipt_id)
                assert status == 200
                assert receipt["document"]["cycle_id"] == receipt_id
                assert receipt["document"]["tenant_id"] == TENANT
                assert any(json.loads(line)["cycle_id"] == receipt_id for line in source_log.read_text().splitlines())
                results.append("both_native_and_worker_receipts_committed")
                denied = check("native_policy_denial_preserved", 200, data={**CASE, "tool": "deny_tool"})
                assert denied["decision"] == "deny" and denied["reason"] == "fixture denies"
                check("native_persistence_failure_denies", 503, data={**CASE, "tool": "source_write_failure"})
                check("wrong_tenant_policy_receipt_denies", 503, data={**CASE, "tool": "wrong_tenant"})
                check("policy_exception_denies", 503, data={**CASE, "tool": "policy_error"})
                check("policy_deadline_denies", 503, data={**CASE, "tool": "policy_timeout"})
                check("worker_storage_failure_denies", 503, target="failed-store")
                check("missing_policy_binding_denies", 503, target="missing-policy")
                check("tenant_storage_isolation", 404, target="other-tenant",
                      path="/v1/receipts/" + receipt_id, method="GET", data=None)
                check("receipt_read_requires_auth", 401, path="/v1/receipts/" + receipt_id,
                      method="GET", data=None, token=None)
                stop(runtime)
                runtime = subprocess.Popen([workerd, "serve", str(configuration)], stdout=wlog, stderr=wlog)
                await_ready(runtime, ports["gate"], wlog.name)
                restored = check("receipt_survives_workerd_process_restart", 200,
                                 path="/v1/receipts/" + receipt_id, method="GET", data=None)
                assert restored == receipt
                print(json.dumps({"runtime": subprocess.check_output([workerd, "--version"], text=True).strip(),
                                  "passed": len(results), "checks": results}, indent=2))
            finally:
                stop(runtime)
                stop(native)


if __name__ == "__main__":
    main()
