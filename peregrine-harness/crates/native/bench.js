// FFI bench: per-op latency for Peregrine substrate via napi-rs.
// Compare against CLI process spawn (~4 ms / op) — FFI should be ~10 µs / op.
const peregrine = require('./peregrine.node');
const REPO = '/tmp/peregrine-ffi-bench';

(async () => {
  // Set up a git repo so capture works.
  const { execSync } = require('child_process');
  require('fs').rmSync(REPO, { recursive: true, force: true });
  require('fs').mkdirSync(REPO, { recursive: true });
  execSync('git init -q && git -c user.email=t@t -c user.name=t commit --allow-empty -m init', { cwd: REPO });
  // 1. Single remember.
  const t0 = process.hrtime.bigint();
  for (let i = 0; i < 1000; i++) {
    peregrine.memoryRemember(REPO, 'alice has 5 orchids in paris', i % 5, null);
  }
  const t1 = process.hrtime.bigint();
  console.log(`1000 remembers: ${Number(t1 - t0) / 1e6} ms (${Number(t1 - t0) / 1e3} µs / op)`);
  // 2. Single recall.
  const t2 = process.hrtime.bigint();
  for (let i = 0; i < 1000; i++) {
    peregrine.memoryRecall(REPO, 'orchids in paris', 5);
  }
  const t3 = process.hrtime.bigint();
  console.log(`1000 recalls:   ${Number(t3 - t2) / 1e6} ms (${Number(t3 - t2) / 1e3} µs / op)`);
  // 3. Gate.
  const t4 = process.hrtime.bigint();
  for (let i = 0; i < 1000; i++) {
    peregrine.gateEvaluate('bash', 'ls -la');
  }
  const t5 = process.hrtime.bigint();
  console.log(`1000 gates:     ${Number(t5 - t4) / 1e6} ms (${Number(t5 - t4) / 1e3} µs / op)`);
  // 4. Capture.
  const t6 = process.hrtime.bigint();
  for (let i = 0; i < 100; i++) {
    peregrine.captureCreate(REPO, '{}', []);
  }
  const t7 = process.hrtime.bigint();
  console.log(`100 captures:   ${Number(t7 - t6) / 1e6} ms (${Number(t7 - t6) / 1e3} µs / op)`);
})();
