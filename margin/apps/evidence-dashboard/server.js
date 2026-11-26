#!/usr/bin/env node
/**
 * Margin evidence-dashboard — zero-dependency status server.
 *
 * Serves live state assembled from repo-tracked + local runtime artifacts:
 *   run/receipts/cycle-*.json          (append-only decision receipts, git-tracked)
 *   ~/.hermes/cron/output/margin-heartbeat.json   (supervisord heartbeat, local)
 *   git log                            (commit stream)
 *   services/apps presence scan        (build completeness, mirrors supervisor)
 *
 * Endpoints:
 *   /                 HTML dashboard (auto-refresh 60s)
 *   /api/status.json  full unified state
 *   /metrics          Prometheus text format (Grafana-ready)
 *   /markdown         Mattermost/Slack digest
 *
 * Modes:
 *   node server.js                 serve on PORT (default 3210)
 *   node server.js --export DIR    write DIR/index.html + DIR/status.json, exit
 *   node server.js --markdown      print digest to stdout, exit
 */
'use strict';
const http = require('http');
const { execSync } = require('child_process');
const fs = require('fs');
const path = require('path');

const PORT = Number(process.env.PORT || 3210);
const REPO = path.resolve(__dirname, '..', '..');
const HEARTBEAT_PATH = path.join(process.env.HOME || '/home/hermes', '.hermes/cron/output/margin-heartbeat.json');
const START_EPOCH_MS = 1790467200 * 1000;              // 2026-09-27T00:00:00Z (mirrors supervisor; was 1792000000 = Oct 14 — fixed)
const SUBMIT_MS = Date.parse('2026-10-11T03:59:00Z');  // Oct 10, 11:59 PM ET
const PHASES = [
  { name: 'build', days: [0, 4], focus: 'ledger+policy+arc adapter wired; schemas enforced' },
  { name: 'dogfood', days: [4, 9], focus: 'TWN dogfood tenant connected; baselines; first actions reconciled' },
  { name: 'scale', days: [9, 12], focus: 'portfolio selection live; earned budget unlocked' },
  { name: 'submit', days: [12, 14], focus: 'public repo, demo video, live reviewer link' },
];
const PLANNED = [
  'services/ledger', 'services/policy', 'services/planner',
  'services/arc-adapter', 'apps/control-plane', 'apps/evidence-dashboard',
];

const readJson = (f, d = null) => { try { return JSON.parse(fs.readFileSync(f, 'utf8')); } catch { return d; } };
const git = (args) => { try { return execSync(`git ${args}`, { cwd: REPO, encoding: 'utf8', timeout: 8000 }).trim(); } catch { return ''; } };

function completeness() {
  return PLANNED.map((p) => ({ path: p, present: fs.existsSync(path.join(REPO, p)) }));
}

function receipts() {
  const dir = path.join(REPO, 'run', 'receipts');
  let files = [];
  try { files = fs.readdirSync(dir).filter((f) => /^cycle-\d+\.json$/.test(f)).sort(); } catch {}
  return files.map((f) => {
    const r = readJson(path.join(dir, f)) || {};
    return {
      receipt_id: r.receipt_id || f.replace('.json', ''),
      emitted_at: r.emitted_at || '',
      phase: r.phase || '',
      authorized: r.authorization ? r.authorization.authorized : null,
      work: (r.work && r.work.work) || '',
      budget: r.state_observed ? r.state_observed.budget_remaining_usdc : null,
      unpushed: r.state_observed ? r.state_observed.unpushed_commits : null,
    };
  }).reverse(); // newest first
}

function commits(n = 15) {
  const out = git(`log --pretty=format:'%h|%ad|%s' --date=format:'%Y-%m-%d %H:%M' -n ${n}`);
  if (!out) return [];
  return out.split('\n').map((l) => { const [h, d, ...s] = l.split('|'); return { hash: h, date: d, subject: s.join('|') }; });
}

function phaseFor(day) {
  if (day < 0) return { name: 'pre-event', focus: 'build-out before event start (supervisor clamps to build)' };
  for (const p of PHASES) if (day >= p.days[0] && day < p.days[1]) return p;
  return { name: 'complete', focus: 'event finished' };
}

function state() {
  const hb = readJson(HEARTBEAT_PATH) || {};
  const now = Date.now();
  const day = (now - START_EPOCH_MS) / 86400000;
  const phase = phaseFor(day);
  const daemonAlive = hb.pid ? fs.existsSync(`/proc/${hb.pid}`) : false;
  const lastCycleAgeH = hb.last_cycle_at ? Math.max(0, (now - Date.parse(hb.last_cycle_at)) / 3600000) : null;
  const lastReceipt = receipts()[0] || null;
  return {
    generated_at: new Date(now).toISOString(),
    event: {
      start_utc: new Date(START_EPOCH_MS).toISOString(),
      submit_by_et: '2026-10-10 23:59 ET',
      submit_ms: SUBMIT_MS,
      days_to_submission: Number(((SUBMIT_MS - now) / 86400000).toFixed(2)),
      event_day: Number(day.toFixed(2)),
    },
    phase: { name: phase.name, focus: phase.focus, table: PHASES },
    daemon: {
      alive: daemonAlive,
      pid: hb.pid || null,
      cycle_count: hb.cycle_count ?? null,
      last_cycle_at: hb.last_cycle_at || null,
      last_cycle_age_hours: lastCycleAgeH === null ? null : Number(lastCycleAgeH.toFixed(2)),
      stale: lastCycleAgeH === null ? true : lastCycleAgeH > 3,
      push_failures: hb.push_failures ?? null,
      actions_executed: hb.actions_executed ?? null,
      actions_denied: hb.actions_denied ?? null,
      stopped: hb.stopped ?? false,
    },
    budget: {
      ledger_usdc: hb.ledger_usdc || '',
      display: hb.ledger_usdc || (lastReceipt && lastReceipt.budget != null ? String(lastReceipt.budget) : '50.00 (bootstrap, untouched)'),
      protected_reserve: '10.00',
    },
    completeness: completeness(),
    receipts: receipts(),
    commits: commits(),
  };
}

/* ---------- renderers ---------- */

function esc(s) { return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;'); }

function renderHtml(st) {
  const e = st.event, d = st.daemon;
  const present = st.completeness.filter((c) => c.present).length;
  const tl = ['pre-event', ...st.phase.table.map((p) => p.name)];
  const cur = st.phase.name === 'pre-event' ? 'pre-event' : st.phase.name;
  const cards = [
    ['Phase', esc(st.phase.name), esc(`event day ${e.event_day < 0 ? e.event_day : '+' + e.event_day}`)],
    ['Submission due', `${e.days_to_submission}d`, esc(e.submit_by_et)],
    ['Daemon', d.alive ? 'UP' : 'DOWN', `pid ${d.pid ?? '—'} · cycle ${d.cycle_count ?? '—'}${d.stale ? ' · STALE' : ''}`],
    ['Budget USDC', esc(st.budget.display), `reserve ${st.budget.protected_reserve} protected`],
    ['Build', `${present}/${st.completeness.length}`, 'services present'],
    ['Actions', `${d.actions_executed ?? '—'} / ${d.actions_denied ?? '—'}`, 'executed / denied'],
  ].map(([t, v, s]) => `<div class="card"><div class="k">${t}</div><div class="v">${v}</div><div class="s">${s}</div></div>`).join('');

  const tlHtml = `<div class="tl">${tl.map((p) =>
    `<div class="seg${p === cur ? ' cur' : ''}${tl.indexOf(p) < tl.indexOf(cur) ? ' done' : ''}">${esc(p)}</div>`).join('')}</div>`;

  const rcpRows = st.receipts.slice(0, 12).map((r) => `<tr>
      <td>${esc(r.receipt_id)}</td><td>${esc(r.emitted_at)}</td><td>${esc(r.phase)}</td>
      <td class="${r.authorized ? 'ok' : 'bad'}">${r.authorized == null ? '—' : (r.authorized ? 'yes' : 'NO')}</td>
      <td>${esc(r.work)}</td><td>${r.budget == null ? '—' : esc(r.budget)}</td></tr>`).join('')
    || '<tr><td colspan="6">no receipts</td></tr>';

  const cmRows = st.commits.map((c) => `<tr><td><code>${esc(c.hash)}</code></td><td>${esc(c.date)}</td><td>${esc(c.subject)}</td></tr>`).join('')
    || '<tr><td colspan="3">—</td></tr>';

  const compRows = st.completeness.map((c) =>
    `<tr><td><code>${esc(c.path)}</code></td><td class="${c.present ? 'ok' : 'bad'}">${c.present ? '✓ present' : '✗ missing'}</td></tr>`).join('');

  return `<!doctype html><html><head><meta charset="utf-8">
<meta http-equiv="refresh" content="60">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Margin — evidence dashboard</title>
<style>
:root{color-scheme:dark}
*{box-sizing:border-box}
body{margin:0;font:14px/1.5 -apple-system,'Segoe UI',Roboto,sans-serif;background:#0b0e14;color:#d7dce5;padding:24px}
h1{font-size:18px;margin:0 0 2px} .sub{color:#7a8496;font-size:12px;margin-bottom:18px}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(160px,1fr));gap:10px;margin-bottom:16px}
.card{background:#121722;border:1px solid #1f2735;border-radius:8px;padding:12px}
.card .k{font-size:11px;text-transform:uppercase;letter-spacing:.06em;color:#7a8496}
.card .v{font-size:22px;font-weight:600;margin:2px 0}
.card .s{font-size:11px;color:#7a8496}
.tl{display:flex;gap:4px;margin-bottom:20px}
.seg{flex:1;text-align:center;padding:7px 4px;background:#121722;border:1px solid #1f2735;border-radius:6px;font-size:12px;color:#7a8496}
.seg.done{color:#9aa5b8;border-color:#2a3346}
.seg.cur{background:#16324f;border-color:#2f6feb;color:#cfe0ff;font-weight:600}
h2{font-size:13px;text-transform:uppercase;letter-spacing:.07em;color:#8b95a7;margin:22px 0 8px}
table{width:100%;border-collapse:collapse;background:#121722;border:1px solid #1f2735;border-radius:8px;overflow:hidden}
th,td{padding:7px 10px;text-align:left;border-bottom:1px solid #1a2230;font-size:12.5px}
th{background:#161d2b;color:#8b95a7;font-size:11px;text-transform:uppercase;letter-spacing:.05em}
tr:last-child td{border-bottom:none}
code{color:#9ecbff;font-size:12px}
.ok{color:#5dd39e}.bad{color:#ff6b6b}
.links{margin-top:18px;color:#7a8496;font-size:12px}
.links a{color:#6ea8fe;text-decoration:none}
.foot{margin-top:14px;color:#5b6474;font-size:11px}
</style></head><body>
<h1>Margin — autonomous P&L agent · evidence dashboard</h1>
<div class="sub">Tameion Agents Hackathon · generated ${esc(st.generated_at)} · repo gitlab twn/ptyktos/margin</div>
<div class="grid">${cards}</div>
${tlHtml}
<h2>Decision receipts (append-only)</h2>
<table><tr><th>receipt</th><th>emitted</th><th>phase</th><th>authorized</th><th>work</th><th>budget</th></tr>${rcpRows}</table>
<h2>Build completeness</h2>
<table><tr><th>service</th><th>status</th></tr>${compRows}</table>
<h2>Commit stream</h2>
<table><tr><th>hash</th><th>date</th><th>subject</th></tr>${cmRows}</table>
<div class="links">raw: <a href="/api/status.json">/api/status.json</a> · <a href="/metrics">/metrics</a> (Prometheus/Grafana) · <a href="/markdown">/markdown</a> (Mattermost/Slack digest)</div>
<div class="foot">heartbeat is local-runtime state; receipts and commits are git-tracked. Live reviewer link = this page.</div>
</body></html>`;
}

function renderMetrics(st) {
  const d = st.daemon, e = st.event;
  const present = st.completeness.filter((c) => c.present).length;
  const m = (name, help, type, val) => `# HELP ${name} ${help}\n# TYPE ${name} ${type}\n${name} ${val}\n`;
  return [
    m('margin_daemon_up', 'Supervisord daemon alive', 'gauge', d.alive ? 1 : 0),
    m('margin_daemon_stale', 'Last cycle older than 3h', 'gauge', d.stale ? 1 : 0),
    m('margin_cycle_count', 'Supervisor cycles completed', 'counter', d.cycle_count ?? 0),
    m('margin_last_cycle_age_hours', 'Hours since last cycle', 'gauge', d.last_cycle_age_hours ?? -1),
    m('margin_actions_executed_total', 'Actions executed', 'counter', d.actions_executed ?? 0),
    m('margin_actions_denied_total', 'Actions denied', 'counter', d.actions_denied ?? 0),
    m('margin_push_failures_total', 'Git push failures', 'counter', d.push_failures ?? 0),
    m('margin_receipts_count', 'Decision receipts on disk', 'gauge', st.receipts.length),
    m('margin_services_present', 'Planned services present', 'gauge', present),
    m('margin_event_day', 'Event day (negative = pre-event)', 'gauge', e.event_day),
    m('margin_days_to_submission', 'Days until submission deadline', 'gauge', e.days_to_submission),
    m('margin_emergency_stopped', 'Emergency stop flag', 'gauge', d.stopped ? 1 : 0),
  ].join('');
}

function renderMarkdown(st) {
  const e = st.event, d = st.daemon;
  const present = st.completeness.filter((c) => c.present);
  const missing = st.completeness.filter((c) => !c.present);
  const rc = st.receipts.slice(0, 5).map((r) =>
    `| ${r.receipt_id} | ${r.emitted_at.slice(0, 16)} | ${r.authorized ? 'auth' : 'DENIED'} | ${r.work} |`).join('\n');
  const cm = st.commits.slice(0, 5).map((c) => `\`${c.hash}\` ${c.subject}`).join(' · ');
  return `## Margin status — ${st.generated_at.slice(0, 16)}Z
**Phase:** ${st.phase.name} (event day ${e.event_day}) · **Submission due:** ${e.submit_by_et} (**${e.days_to_submission}d left**)
**Daemon:** ${d.alive ? 'UP' : '**DOWN**'} (pid ${d.pid ?? '—'}, cycle ${d.cycle_count ?? '—'}${d.stale ? ', **STALE**' : ''}) · push_failures ${d.push_failures ?? '—'} · actions ${d.actions_executed ?? '—'}/${d.actions_denied ?? '—'} (exec/denied)
**Budget:** ${st.budget.display} USDC · reserve ${st.budget.protected_reserve} protected
**Build:** ${present.length}/${st.completeness.length} services — ✓ ${present.map((p) => p.path.split('/').pop()).join(', ') || '—'} · ✗ ${missing.map((p) => p.path.split('/').pop()).join(', ') || '—'}

| receipt | emitted | auth | work |
|---|---|---|---|
${rc || '| — | — | — | — |'}

**Commits:** ${cm || '—'}`;
}

/* ---------- modes ---------- */

const args = process.argv.slice(2);
if (args[0] === '--markdown') {
  console.log(renderMarkdown(state()));
  process.exit(0);
}
if (args[0] === '--export') {
  const dir = args[1] || 'public';
  fs.mkdirSync(dir, { recursive: true });
  const st = state();
  fs.writeFileSync(path.join(dir, 'index.html'), renderHtml(st));
  fs.writeFileSync(path.join(dir, 'status.json'), JSON.stringify(st, null, 2));
  console.log(`exported ${dir}/index.html + ${dir}/status.json`);
  process.exit(0);
}

const server = http.createServer((req, res) => {
  const p = req.url.split('?')[0];
  const send = (code, type, body) => { res.writeHead(code, { 'Content-Type': type }); res.end(body); };
  try {
    const st = state();
    if (p === '/' || p === '/index.html') return send(200, 'text/html; charset=utf-8', renderHtml(st));
    if (p === '/api/status.json') return send(200, 'application/json', JSON.stringify(st, null, 2));
    if (p === '/metrics') return send(200, 'text/plain; version=0.0.4', renderMetrics(st));
    if (p === '/markdown') return send(200, 'text/plain; charset=utf-8', renderMarkdown(st));
    if (p === '/healthz') return send(200, 'text/plain', 'ok');
    return send(404, 'text/plain', 'not found — / /api/status.json /metrics /markdown');
  } catch (err) {
    return send(500, 'text/plain', `dashboard error: ${err.message}`);
  }
});
server.listen(PORT, () => console.log(`margin evidence-dashboard on http://localhost:${PORT} (repo ${REPO})`));
