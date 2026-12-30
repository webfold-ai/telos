// Runtime adapter only. Auth, wire validation and policy/receipt binding live in Rust.
import { DurableObject } from "cloudflare:workers";
import {
  initSync, configuration_valid, preflight, GateExchange, validate_storage_record,
} from "./dist/pkg/telos_gate_worker.js";
import wasm from "./dist/pkg/telos_gate_worker_bg.wasm";

initSync({ module: wasm });

const REQUEST_LIMIT = 64 * 1024;
const POLICY_LIMIT = 120 * 1024;

function reply(value) {
  return new Response(value.body, {
    status: value.status,
    headers: { "content-type": "application/json", "cache-control": "no-store" },
  });
}

function unavailable() {
  return reply({ status: 503, body: '{"error":"authority_unavailable"}' });
}

async function readBounded(message, maximum, signal) {
  if (!message.body) return "";
  const reader = message.body.getReader();
  const abort = () => { void reader.cancel().catch(() => {}); };
  signal.addEventListener("abort", abort, { once: true });
  const chunks = [];
  let total = 0;
  try {
    for (;;) {
      if (signal.aborted) throw new Error("deadline");
      const { done, value } = await reader.read();
      if (signal.aborted) throw new Error("deadline");
      if (done) break;
      total += value.byteLength;
      if (total > maximum) {
        await reader.cancel();
        throw new RangeError("body limit");
      }
      chunks.push(value);
    }
  } finally {
    signal.removeEventListener("abort", abort);
    reader.releaseLock();
  }
  const bytes = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) { bytes.set(chunk, offset); offset += chunk.byteLength; }
  return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
}

function receiptStub(env, id) {
  const name = JSON.stringify([env.TELOS_TENANT_ID, id]);
  return env.RECEIPTS.get(env.RECEIPTS.idFromName(name));
}

async function withDeadline(operation, timeout) {
  const controller = new AbortController();
  let timer;
  const expiry = new Promise((_, reject) => {
    timer = setTimeout(() => { controller.abort(); reject(new Error("deadline")); }, timeout);
  });
  try { return await Promise.race([operation(controller.signal), expiry]); }
  finally { clearTimeout(timer); }
}

export default {
  async fetch(request, env) {
    const path = new URL(request.url).pathname;
    const checked = JSON.parse(preflight(
      request.method, path, request.headers.get("authorization") ?? "", env.TELOS_GATE_TOKEN ?? "",
    ));
    if (checked.status !== 0) return reply(checked);
    if (!configuration_valid(env.TELOS_GATE_TOKEN ?? "", env.TELOS_POLICY_TOKEN ?? "", env.TELOS_TENANT_ID ?? "")
        || !env.POLICY || !env.RECEIPTS) return unavailable();
    const timeout = Number(env.POLICY_TIMEOUT_MS ?? "5000");
    if (!Number.isInteger(timeout) || timeout < 100 || timeout > 30000) return unavailable();
    try {
      return await withDeadline(async (signal) => {
        const existingId = path.startsWith("/v1/receipts/") ? path.slice("/v1/receipts/".length) : null;
        if (existingId) {
          const stored = await receiptStub(env, existingId).fetch(new Request(
            "https://receipt.internal/" + existingId, { signal },
          ));
          if (stored.status === 404) return reply({ status: 404, body: '{"error":"not_found"}' });
          if (stored.status !== 200) return unavailable();
          const body = await readBounded(stored, POLICY_LIMIT, signal);
          if (!validate_storage_record(body, env.TELOS_TENANT_ID, existingId)) return unavailable();
          return reply({ status: 200, body });
        }
        let body;
        try { body = await readBounded(request, REQUEST_LIMIT, signal); }
        catch (error) {
          if (error instanceof RangeError) return reply({ status: 413, body: '{"error":"payload_too_large"}' });
          if (error instanceof TypeError) return reply({ status: 400, body: '{"error":"bad_request"}' });
          throw error;
        }
        const random = crypto.getRandomValues(new Uint8Array(12));
        const id = "telos_" + Array.from(random, (v) => v.toString(16).padStart(2, "0")).join("");
        let exchange;
        try {
          exchange = new GateExchange(body, env.TELOS_TENANT_ID, id, BigInt(Math.floor(Date.now() / 1000)));
        } catch {
          return reply({ status: 400, body: '{"error":"bad_request"}' });
        }
        try {
          const evaluated = await env.POLICY.fetch(new Request(
            "https://telos-policy.internal/internal/v1/gate/evaluate",
            {
              method: "POST", redirect: "manual", signal,
              headers: {
                authorization: "Bearer " + env.TELOS_POLICY_TOKEN,
                "content-type": "application/json",
              },
              body: exchange.policy_request(),
            },
          ));
          if (evaluated.status !== 200 || !/^application\/json(?:\s*;|$)/i.test(evaluated.headers.get("content-type") ?? "")) {
            await evaluated.body?.cancel();
            return unavailable();
          }
          const write = exchange.accept_policy(await readBounded(evaluated, POLICY_LIMIT, signal));
          const persisted = await receiptStub(env, id).fetch(new Request(
            "https://receipt.internal/" + id,
            { method: "PUT", body: write, signal, headers: { "content-type": "application/json" } },
          ));
          if (persisted.status !== 201) {
            await persisted.body?.cancel();
            return unavailable();
          }
          return reply(JSON.parse(exchange.acknowledge(await readBounded(persisted, 1024, signal))));
        } finally { exchange.free(); }
      }, timeout);
    } catch {
      // No exception text, policy details or credentials are exposed.
      return unavailable();
    }
  },
};

export class ReceiptLog extends DurableObject {
  async fetch(request) {
    const id = new URL(request.url).pathname.slice(1);
    if (request.method === "GET") {
      const body = await this.ctx.storage.get("receipt");
      if (body === undefined) return new Response(null, { status: 404 });
      if (!validate_storage_record(body, this.env.TELOS_TENANT_ID, id))
        return new Response(null, { status: 500 });
      return new Response(body);
    }
    if (request.method !== "PUT") return new Response(null, { status: 405 });
    const controller = new AbortController();
    let body;
    try { body = await readBounded(request, POLICY_LIMIT, controller.signal); }
    catch { return new Response(null, { status: 400 }); }
    if (!validate_storage_record(body, this.env.TELOS_TENANT_ID, id))
      return new Response(null, { status: 400 });
    const record = JSON.parse(body);
    const stored = await this.ctx.storage.transaction(async (transaction) => {
      const previous = await transaction.get("receipt");
      if (previous !== undefined && previous !== body) return false;
      await transaction.put("receipt", body);
      return true;
    });
    if (!stored) return new Response(null, { status: 409 });
    return Response.json({
      persisted: true, tenant: record.tenant, receipt_id: record.receipt_id, hash: record.hash,
    }, { status: 201 });
  }
}
