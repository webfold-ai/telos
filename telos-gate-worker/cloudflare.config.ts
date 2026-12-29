import { bindings, defineConfig, exports } from "cf/config";

export default defineConfig({
  worker: {
    name: "telos-gate",
    entrypoint: "worker.mjs",
    // Shared, tested baseline for Cloudflare, raw workerd and OpenCompute.
    compatibilityDate: "2026-12-15",
    workersDev: false,
    previewUrls: false,
    observability: { enabled: true, redactQueryString: true, traces: { enabled: true } },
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
