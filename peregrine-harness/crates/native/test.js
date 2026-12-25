// FFI smoke test: load Peregrine as a Node.js native module and call functions.
// Per the user's direction: Peregrine substrate lives in Rust; pi loads it in-process
// via napi-rs FFI. No CLI socket, no separate daemon. The JS surface is the
// thin shim — Rust does the heavy lifting.
const peregrine = require('./peregrine.node');
const path = require('path');

const REPO = '/tmp/peregrine-ffi-test';

(async () => {
  // Set up a temp repo.
  require('fs').rmSync(REPO, { recursive: true, force: true });
  require('fs').mkdirSync(REPO, { recursive: true });
  // 1. Ping.
  console.log('ping:', peregrine.ping());
  // 2. FFI dispatch: memory_remember.
  const id1 = peregrine.memoryRemember(REPO, 'alice has 5 orchids in paris', 0, null);
  console.log('remember 1:', id1);
  const id2 = peregrine.memoryRemember(REPO, 'alice works at acme', 0, null);
  console.log('remember 2:', id2);
  const id3 = peregrine.memoryRemember(REPO, 'bob races sailboats', 1, null);
  console.log('remember 3:', id3);
  // 3. FFI dispatch: memory_recall.
  const hits = peregrine.memoryRecall(REPO, 'orchids in paris', 5);
  console.log('recall orchids:', hits.length, 'hits');
  hits.forEach(h => console.log('  ', h.id, h.score, h.text));
  // 4. FFI dispatch: gate_evaluate.
  const allow = peregrine.gateEvaluate('bash', 'ls -la');
  console.log('gate ls:', allow);
  const deny = peregrine.gateEvaluate('bash', 'rm -rf /');
  console.log('gate rm -rf:', deny);
  // 5. FFI dispatch: event_append.
  peregrine.eventAppend(REPO, 'tool_call', 'bash: ls -la');
  console.log('event appended');
  // 6. FFI dispatch: ont_session_start.
  peregrine.ontSessionStart(REPO, 'pi', 'session-test-1');
  console.log('ont session started');
  // 7. FFI dispatch: capture_create.
  const cp = peregrine.captureCreate(REPO, '{}', []);
  console.log('capture:', cp);
})();
