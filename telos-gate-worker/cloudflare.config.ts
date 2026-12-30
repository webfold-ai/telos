import { bindings, defineConfig, exports } from "cf/config";

export default defineConfig({
  worker: {
    name: "telos-gate",
    entrypoint: "worker.mjs",
    // Shared, tested baseline for Cloudflare, raw workerd and OpenCompute.
    compatibilityDate: "2026-12-15",
    workersDev: false,
    previewUrls: false,
    // Common profile: explicit application logs, without automatic request URLs.
    // OpenCompute 0.5.0 rejects query-redaction metadata and persisted traces.
    observability: { enabled: true, logs: { enabled: true, persist: true, invocationLogs: false } },
    exports: { ReceiptLog: exports.durableObject({ storage: "sqlite" }) },
    env: {
      TELOS_GATE_TOKEN: bindings.secret(),
      TELOS_POLICY_TOKEN: bindings.secret(),
      // No default tenant: the gate fails closed until explicitly configured.
      TELOS_TENANT_ID: bindings.text(process.env.TELOS_TENANT_ID ?? ""),
      POLICY_TIMEOUT_MS: bindings.text("5000"),
      POLICY: bindings.worker({ worker: "telos-policy-authority" }),
      RECEIPTS: bindings.durableObject({ worker: "telos-gate", exportName: "ReceiptLog" }),
    },
  },
});
