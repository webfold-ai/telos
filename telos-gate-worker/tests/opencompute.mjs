// Isolated, local-only OpenCompute acceptance. Never selects a saved target or
// reads a user's Cloudflare token. The portable daemon owns temporary test keys.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { access, cp, mkdir, mkdtemp, readFile, rm, statfs, symlink, writeFile } from "node:fs/promises";
import { request as httpRequest } from "node:http";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const edge = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const binary = process.env.OCD_BIN ?? "ocd";
const telos = edge;
const evidence = process.env.EVIDENCE_DIR ? resolve(process.env.EVIDENCE_DIR) : null;
const temporary = await mkdtemp(join(tmpdir(), "telos-ocd-"));
const privateRoot = join(temporary, "instance");
const cf = join(edge, "node_modules/.bin/cf");
const tokens = [];
const results = [];
const tenant = "123e4567-e89b-12d3-a456-426614174000";
const gateToken = "test-worker-gate-token-0123456789";
const policyToken = "test-policy-token-0123456789";
let runtime;
let runtimeDiagnostics = "";
const compatibilityDate = "2026-12-15";
let native;
let ready;
let clientHost;
let localToken;
let policyPort;
let capacityAdjusted = false;

function redact(value) {
  for (const secret of tokens) value = value.split(secret).join("[redacted test credential]");
  return value;
}

async function log(name, value) {
  if (evidence) {
    await mkdir(evidence, { recursive: true });
    await writeFile(join(evidence, `${name}.log`), redact(value));
  }
}

async function run(command, args, cwd, extra = {}) {
  const child = spawn(command, args, { cwd, env: {
    ...process.env, CF_SEND_TELEMETRY: "false", DO_NOT_TRACK: "1", CI: "true",
    NO_PROXY: "127.0.0.1,localhost,.localhost", no_proxy: "127.0.0.1,localhost,.localhost", ...extra,
  }, stdio: ["ignore", "pipe", "pipe"] });
  let output = "";
  child.stdout.on("data", (data) => { output += data; });
  child.stderr.on("data", (data) => { output += data; });
  const timer = setTimeout(() => child.kill("SIGKILL"), 60000);
  const [code] = await once(child, "exit").finally(() => clearTimeout(timer));
  if (code !== 0) throw new Error(redact(`${command} ${args.join(" ")} failed (${code}):\n${output}`));
  return output;
}

async function stop(child, stdin = false) {
  if (!child || child.exitCode !== null) return;
  const ended = once(child, "exit");
  if (stdin) child.stdin.end(); else child.kill("SIGTERM");
  const result = await Promise.race([ended.then(() => true), delay(15000, false, { ref: false })]);
  if (!result) { child.kill("SIGKILL"); await ended; }
}

async function startPortable() {
  // Node's stdio "pipe" can be a socketpair; OpenCompute intentionally requires
  // a real pipe for --lifetime-stdin. Use its documented signal shutdown here.
  const child = spawn(binary, ["portable", "--data-dir", privateRoot,
    "--listen", "127.0.0.1:0", "--no-update-check"],
  { stdio: ["ignore", "pipe", "pipe"] });
  runtime = child;
  let errors = "";
  child.stderr.on("data", (data) => { errors = (errors + data).slice(-128000); runtimeDiagnostics = (runtimeDiagnostics + data).slice(-128000); });
  child.stdout.on("data", (data) => { runtimeDiagnostics = (runtimeDiagnostics + data).slice(-128000); });
  const lines = createInterface({ input: child.stdout });
  let event;
  try { event = await new Promise((accept, reject) => {
    const timer = setTimeout(() => { child.kill("SIGTERM"); reject(new Error("OpenCompute readiness timeout")); }, 60000);
    child.once("error", (error) => { clearTimeout(timer); reject(error); });
    child.once("exit", (code) => { clearTimeout(timer); reject(new Error(`OpenCompute exited (${code}): ${redact(errors)}`)); });
    lines.on("line", (line) => {
      let value;
      try { value = JSON.parse(line); } catch { return; }
      if (value.event === "ready") { clearTimeout(timer); accept(value); }
    });
  }).finally(() => lines.close()); } catch (error) {
    // v0.5.0 defaults the degraded-health watermark to 10 GiB. Small disposable
    // CI filesystems cannot admit that value even with ample free space. Change
    // only this NEW test root's degraded watermark, preserving the 2 GiB hard
    // stop reserve. Never touch an operator's existing instance configuration.
    if (!capacityAdjusted && String(error).includes("disk_degraded_free_bytes exceeds the data filesystem capacity")) {
      const status = await statfs(temporary);
      const capacity = status.bsize * status.blocks;
      const available = status.bsize * status.bavail;
      const configFile = join(privateRoot, "compute.toml");
      const config = await readFile(configFile, "utf8");
      const stopBytes = Number(config.match(/^disk_stop_writes_free_bytes = (\d+)$/m)?.[1]);
      const degradedBytes = Math.floor(capacity * 0.75);
      assert.ok(Number.isSafeInteger(stopBytes) && degradedBytes > stopBytes && available > degradedBytes,
        "test filesystem lacks space to preserve OpenCompute's hard stop reserve");
      assert.match(config, /^disk_degraded_free_bytes = \d+$/m);
      await writeFile(configFile, config.replace(/^disk_degraded_free_bytes = \d+$/m,
        `disk_degraded_free_bytes = ${degradedBytes}`));
      capacityAdjusted = true;
      await log("opencompute-test-disk-watermark", JSON.stringify({ capacity, available,
        disk_degraded_free_bytes: degradedBytes, disk_stop_writes_free_bytes: stopBytes,
        scope: "fresh disposable local test instance only" }, null, 2));
      return startPortable();
    }
    throw error;
  }
  assert.equal(event.v, 1);
  assert.match(event.origin, /^http:\/\/127\.0\.0\.1:\d+$/);
  for (const name of ["admin.token", "deployer.token", "read-only.token"]) {
    const token = (await readFile(join(privateRoot, "run/keys", name), "utf8")).trim();
    tokens.push(token);
    if (name === "deployer.token") localToken = token;
  }
  await log("opencompute-runtime-start", errors);
  ready = event;
  clientHost = undefined;
  runtime = child;
}

function deploymentEnvironment() {
  return {
    CLOUDFLARE_API_BASE_URL: ready.apiBaseUrl,
    CLOUDFLARE_ACCOUNT_ID: ready.instanceId,
    CLOUDFLARE_API_TOKEN: localToken,
  };
}

async function project(name, source, bindings = {}) {
  const directory = join(temporary, name);
  await mkdir(directory, { recursive: true });
  await symlink(join(edge, "node_modules"), join(directory, "node_modules"), "dir");
  const { devDependencies } = JSON.parse(await readFile(join(edge, "package.json"), "utf8"));
  await writeFile(join(directory, "package.json"), JSON.stringify({ name, private: true, type: "module", devDependencies }));
  await cp(join(edge, "vite.config.ts"), join(directory, "vite.config.ts"));
  await writeFile(join(directory, "worker.mjs"), source);
  const env = Object.entries(bindings).map(([key, worker]) => `${JSON.stringify(key)}: bindings.worker({worker:${JSON.stringify(worker)}})`).join(",");
  await writeFile(join(directory, "cloudflare.config.ts"), `import {bindings,defineConfig} from "cf/config";
export default defineConfig({worker:{name:${JSON.stringify(name)},entrypoint:"worker.mjs",compatibilityDate:"2026-12-15",workersDev:false,previewUrls:false,env:{${env}}}});\n`);
  await log(`${name}-build`, await run(cf, ["build", "--mode", "production"], directory));
  return directory;
}

async function deploy(directory, name, secretFile) {
  const args = ["deploy", "--prebuilt", "--mode", "production"];
  if (secretFile) args.push("--secrets-file", secretFile);
  await log(`${name}-deploy`, await run(cf, args, directory, deploymentEnvironment()));
}

async function discoverClientHost() {
  if (clientHost) return clientHost;
  const response = await fetch(`${ready.apiBaseUrl}/accounts/${ready.instanceId}/open-compute/workers/telos-fixture-client/endpoints`, {
    headers: { authorization: `Bearer ${localToken}` }, signal: AbortSignal.timeout(5000),
  });
  assert.equal(response.status, 200);
  const payload = await response.json();
  assert.equal(payload.success, true);
  assert.ok(Array.isArray(payload.result));
  const local = payload.result.filter((endpoint) => endpoint.kind === "local_origin"
    && endpoint.transport === "local_http" && endpoint.scope === "local_machine");
  assert.equal(local.length, 1);
  const endpoint = new URL(local[0].url);
  assert.equal(endpoint.protocol, "http:");
  assert.equal(endpoint.hostname, `telos-fixture-client.${ready.instanceId}.localhost`);
  assert.equal(endpoint.port, new URL(ready.origin).port);
  assert.equal(endpoint.pathname, "/");
  assert.equal(endpoint.username + endpoint.password + endpoint.search + endpoint.hash, "");
  clientHost = endpoint.host;
  return clientHost;
}

async function appRequest(path, { method, body, token = gateToken, headers = {} } = {}) {
  const host = await discoverClientHost();
  // Node fetch may replace a custom Host with the destination IP. Keep TCP on
  // the validated loopback origin and send OCD's discovered virtual host.
  return new Promise((accept, reject) => {
    const request = httpRequest(`${ready.origin}${path}`, {
      method: method ?? (body === undefined ? "GET" : "POST"),
      headers: { ...(token ? { authorization: `Bearer ${token}` } : {}),
        "content-type": "application/json", ...headers, host },
      signal: AbortSignal.timeout(12000),
    }, (response) => {
      const chunks = [];
      let length = 0;
      response.on("error", reject);
      response.on("aborted", () => reject(new Error("OpenCompute response aborted")));
      response.on("data", (chunk) => {
        length += chunk.length;
        if (length > 1024 * 1024) {
          request.destroy(new Error("OpenCompute test response exceeds 1 MiB"));
          return;
        }
        chunks.push(chunk);
      });
      response.on("end", () => {
        const raw = Buffer.concat(chunks).toString("utf8");
        let value;
        try { value = JSON.parse(raw); } catch { value = raw; }
        const responseHeaders = new Headers();
        for (const [name, values] of Object.entries(response.headers)) {
          for (const value of Array.isArray(values) ? values : [values]) {
            if (value !== undefined) responseHeaders.append(name, value);
          }
        }
        accept({ status: response.statusCode, value, headers: responseHeaders });
      });
    });
    request.on("error", reject);
    request.end(body === undefined ? undefined : JSON.stringify(body));
  });
}

async function check(name, callback) {
  await callback();
  results.push(name);
  console.log(`ok ${results.length} - ${name}`);
}

async function nativePolicy() {
  const listener = createServer();
  listener.listen(0, "127.0.0.1");
  await once(listener, "listening");
  policyPort = listener.address().port;
  await new Promise((accept) => listener.close(accept));
  const fixture = process.env.TELOS_POLICY_FIXTURE ?? resolve(telos, "../telos-gate-core/target/debug/examples/policy_fixture");
  const output = join(temporary, "native-receipts.jsonl");
  native = spawn(fixture, [`127.0.0.1:${policyPort}`, output], { stdio: ["ignore", "ignore", "pipe"] });
  let errors = "";
  native.stderr.on("data", (data) => { errors += data; });
  for (let attempt = 0; attempt < 100; attempt++) {
    if (native.exitCode !== null) throw new Error(redact(`Native policy fixture exited: ${errors}`));
    try {
      const response = await fetch(`http://127.0.0.1:${policyPort}/healthz`, { signal: AbortSignal.timeout(1000) });
      if (response.ok) return;
    } catch { /* Starting. */ }
    await delay(50);
  }
  throw new Error("Native policy fixture did not listen");
}


const gateCase = { version: 1, tool: "argocd_sync", side_effect: "destructive", integration: "argocd",
  args_summary: '{"name":"fixture-api"}', caller: "sre-mcp", investigation_id: "inv_fixture" };
let savedReceipt;
try {
  await startPortable();
  await check("OpenCompute portable account is ready", async () => {
    const response = await fetch(`${ready.apiBaseUrl}/open-compute/capabilities`, {
      headers: { authorization: `Bearer ${localToken}` }, signal: AbortSignal.timeout(5000),
    });
    assert.equal(response.status, 200);
    const capabilities = await response.json();
    assert.equal(capabilities.success, true);
    const maximum = capabilities.result.compatibility.binary_maximum_date;
    assert.match(maximum, /^\d{4}-\d{2}-\d{2}$/);
    assert.ok(compatibilityDate <= maximum, `Artifact compatibility date ${compatibilityDate} exceeds OpenCompute maximum ${maximum}`);
    await log("opencompute-capabilities", JSON.stringify(capabilities, null, 2));
  });
  await nativePolicy();
  const policy = await project("telos-policy-authority", `// Test bridge to GateService and its real file receipt log.\nexport default {fetch(request) {return fetch(new Request("http://127.0.0.1:${policyPort}/internal/v1/gate/evaluate", request));}};\n`);
  await deploy(policy, "telos-policy-authority");
  const gate = join(temporary, "gate");
  await mkdir(gate);
  for (const name of ["worker.mjs", "cloudflare.config.ts", "vite.config.ts", "package.json", "dist"]) {
    await cp(join(edge, name), join(gate, name), { recursive: true });
  }
  await symlink(join(edge, "node_modules"), join(gate, "node_modules"), "dir");
  await log("telos-gate-build", await run(cf, ["build", "--mode", "production"], gate, { TELOS_TENANT_ID: tenant }));
  const secrets = join(temporary, "test-secrets.json");
  tokens.push(gateToken, policyToken);
  await writeFile(secrets, JSON.stringify({ TELOS_GATE_TOKEN: gateToken, TELOS_POLICY_TOKEN: policyToken }), { mode: 0o600 });
  await deploy(gate, "telos-gate", secrets);
  const client = await project("telos-fixture-client", `export default {fetch(request, env) {return env.GATE.fetch(request);}};\n`, { GATE: "telos-gate" });
  await deploy(client, "telos-fixture-client");
  await check("Rust gate is reached through an OpenCompute service binding", async () => {
    const health = await appRequest("/healthz", { token: null });
    assert.equal(health.status, 200, JSON.stringify(health.value));
    const response = await appRequest("/v1/gate", { body: gateCase });
    assert.equal(response.status, 200, JSON.stringify(response.value));
    assert.equal(response.value.decision, "allow");
    const receipt = await appRequest(`/v1/receipts/${response.value.receipt.id}`);
    assert.equal(receipt.status, 200, JSON.stringify(receipt.value));
    assert.equal(receipt.value.document.tenant_id, tenant);
    savedReceipt = { id: response.value.receipt.id, value: receipt.value };
    const rows = (await readFile(join(temporary, "native-receipts.jsonl"), "utf8")).trim().split("\n").map(JSON.parse);
    assert.ok(rows.some((row) => row.cycle_id === savedReceipt.id));
  });
  await check("Missing and invalid credentials remain unauthorized", async () => {
    assert.equal((await appRequest("/v1/gate", { body: gateCase, token: null })).status, 401);
    assert.equal((await appRequest("/v1/gate", { body: gateCase, token: "wrong-test-token" })).status, 401);
    assert.equal((await appRequest(`/v1/receipts/${savedReceipt.id}`, { token: null })).status, 401);
  });
  await check("Policy denial stays denied and cross-tenant policy data fails closed", async () => {
    const denied = await appRequest("/v1/gate", { body: { ...gateCase, tool: "deny_tool" } });
    assert.equal(denied.status, 200);
    assert.equal(denied.value.decision, "deny");
    assert.equal((await appRequest("/v1/gate", { body: { ...gateCase, tool: "wrong_tenant" } })).status, 503);
  });
  await check("Failed source receipt writes and policy errors never authorize", async () => {
    for (const tool of ["source_write_failure", "policy_error"]) {
      const response = await appRequest("/v1/gate", { body: { ...gateCase, tool } });
      assert.equal(response.status, 503, JSON.stringify(response.value));
      assert.notEqual(response.value.decision, "allow");
    }
  });
  await check("Concurrent requests persist distinct fenced receipts", async () => {
    const replies = await Promise.all(Array.from({ length: 6 }, () => appRequest("/v1/gate", { body: gateCase })));
    for (const response of replies) assert.equal(response.status, 200, JSON.stringify(response.value));
    assert.equal(new Set(replies.map((response) => response.value.receipt.id)).size, replies.length);
    for (const response of replies) {
      const stored = await appRequest(`/v1/receipts/${response.value.receipt.id}`);
      assert.equal(stored.status, 200);
      assert.equal(stored.value.document.cycle_id, response.value.receipt.id);
    }
  });
  await stop(runtime);
  runtime = undefined;
  await startPortable();
  await check("Deployments and SQLite receipts survive an OpenCompute restart", async () => {
    const restored = await appRequest(`/v1/receipts/${savedReceipt.id}`);
    assert.equal(restored.status, 200, JSON.stringify(restored.value));
    assert.deepEqual(restored.value, savedReceipt.value);
  });
  await stop(runtime);
  runtime = undefined;
  await check("Portable credentials are removed on shutdown", async () => {
    for (const name of ["admin.token", "deployer.token", "read-only.token"]) {
      await assert.rejects(access(join(privateRoot, "run/keys", name)));
    }
  });
  const report = { runtime: (await run(binary, ["--version"], edge)).trim(), local_only: true,
    native_gate_service: true, fixture_policy_not_cedar_zen: true,
    passed: results.length, checks: results };
  await log("opencompute-result", JSON.stringify(report, null, 2));
  console.log(JSON.stringify(report, null, 2));
} catch (error) {
  await log("opencompute-failure", String(error));
  await log("opencompute-runtime-diagnostics", runtimeDiagnostics);
  throw error;
} finally {
  await stop(runtime);
  await stop(native);
  await rm(temporary, { recursive: true, force: true });
}
