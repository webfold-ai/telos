/**
 * Restored source (Harness-policy T4, Operately t4-consumers-read-the-the-HRFe7bhXhY9afoADv6xiFL): this is the
 * adapter installed on the owner's workstation at ~/.pi/agent/extensions/peregrine-governance/, copied on
 * 2026-12-17 from a read-only copy - index.ts sha256 b825a9209a6a46788483defcdd82b4ebb247c592a4bafa31a506dca6b2a69254 (mtime 2026-11-29T12:02:27+11:00), rules.ts sha256
 * 5c5578b864c2933e5e48478ec36c5a5b690cf57c06b0305b1748c025fc8b50e5 (mtime 2026-11-22T12:34:14+11:00) - after #64 (08a1efdaa, 2026-11-28) dropped the previous source from this tree.
 * The copy is verbatim except for four private-shape defaults a public tree cannot carry, each now environment-only
 * (PEREGRINE_SEAM_BIN, OPERATELY_URL, and HOME in both files), and for the `tool_result` handler added beside
 * `tool_call` (the post-tool redaction seam; see docs/peregrine-governance.md). The installed copy predates that
 * handler: until the deployment (T7's unit) carries this file, nothing is installed by hand.
 *
 * Operately item 653 (the owner's ruling e16753, 18 Dec: Rust, no TypeScript): the adapter's rules moved into
 * telos-hook. rules.ts is deleted; every rule it held - the task binding, the write boundary, the lane, commit
 * and completion-claim rules, the read-only allowance - is Rust (`telos-hook harness pi-floor`), and this file
 * is the loader: it registers the binding tool, renders the prompt, and execs the hook for the pre-tool and
 * post-tool phases. docs/peregrine-governance.md is the contract.
 */
/**
 * peregrine-governance: the Pi adapter of the peregrine/telos agent harness
 * (replaces ptyktos-gate.ts, and the retired intent-governance.ts).
 *
 * Naming: the "intent" product name is retired. telos owns the core (policy, runtime,
 * the canonical operating text) and peregrine-agent owns the harness surfaces
 * (intent-cli, intent-tui, intent-harness) and this Pi binding. The harness binary on a
 * given host may still be called `intent`; the binary name is configurable
 * (PEREGRINE_HARNESS_BIN / TELOS_HARNESS_BIN, legacy INTENT_HARNESS_BIN).
 *
 * It lives in extensions/peregrine-governance/ with every other Pi extension. It used to
 * sit under crates/intent/crates/intent-harness-adapters/pi, inside the retired intent
 * repository.
 *
 * The operating rules below are duplicated in telos, which owns the core:
 * telos-runtime/src/orca.rs::worker_brief is the canonical text a launched worker
 * is held to. Keep the two in agreement - the contract is derived from the task's
 * own definition of done, never from a fixed checklist.
 *
 * Owner order 2026-10-05: workflow rules are enforced at the tool-call boundary, not
 * in prose. Every Pi agent loads this extension, so the rules below hold for every
 * agent whether or not it read a playbook.
 *
 * What changed versus ptyktos-gate.ts and why:
 *   - NO MODAL. ptyktos-gate.ts opened ctx.ui.select("Override?") on rm -rf; unattended
 *     agents hung there indefinitely, and its allow branch compared the answer with "Yes"
 *     while the option was "Yes, run anyway", so the override could never succeed. Every
 *     decision here is deterministic and the block reason names the allowed alternative.
 *   - FAIL CLOSED. ptyktos-gate.ts returned allow when its Cedar binary (`ptyktos`) was
 *     missing, and it is missing on this host, so its escalation path was dead code.
 *   - TASK BINDING. Mutating tools are refused until the session is bound to an Operately
 *     task (auto-bound from the brief when it names one, else via the bind_task tool).
 *   - COMPLETION CLAIMS. worker_done is refused unless it carries the evidence the owner
 *     requires; commits must reference the bound task.
 *   - RULES IN THE PROMPT. Every agent loop gets the operating rules and the bound task
 *     appended to its system prompt (before_agent_start), so they are always found.
 *
 * Policy seam: when the harness binary (PEREGRINE_HARNESS_BIN / TELOS_HARNESS_BIN, legacy
 * INTENT_HARNESS_BIN; default `intent`) answers
 * `<harness> harness pi-floor --tool <name> --input <json>` with JSON
 * {"decision":"allow"|"deny","reason":"..."}, that decision is final (telos Cedar + Zen
 * tables live behind it). This adapter holds no rule of its own: if the binary cannot
 * answer, no verdict arrives and the call is not refused here (the contract and its
 * fail-open are stated in docs/peregrine-governance.md).
 */

import { execFile, execFileSync, spawnSync } from "node:child_process";
import { appendFileSync, mkdirSync } from "node:fs";
import { promisify } from "node:util";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";

// Operately ids end in a 20-22 character base62 suffix. The rule is the hook's now
// (`telos-hook`'s `pi_floors::TASK_ID_PATTERN`); the adapter keeps only the match it needs
// to auto-bind a session from its brief.
const TASK_ID_RE = /\b[a-z0-9]+(?:-[a-z0-9]+)*-[A-Za-z0-9]{20,22}\b/;

const execFileP = promisify(execFile);
const HARNESS_BIN =
	process.env.PEREGRINE_HARNESS_BIN ?? process.env.TELOS_HARNESS_BIN ?? process.env.INTENT_HARNESS_BIN ?? "intent";
// Policy seam binary (owner, 2026-11-29: point the Pi seam at telos-hook). Separate from
// HARNESS_BIN because `intent context` (the context pack) has no telos-hook equivalent.
const SEAM_BIN = process.env.PEREGRINE_SEAM_BIN ?? "telos-hook";
// The hook binary the workflow floors, the binding and the post-tool seam run in.
const TELOS_HOOK_BIN = process.env.TELOS_HOOK_BIN ?? "telos-hook";
// The hook binary the workflow floors, the binding and the post-tool seam run in.
// The steering fix (rules 7-8 and the CONTEXT measurement) can be turned off with
// PEREGRINE_STEERING_FIX=0, which is how it is A/B-measured and how it can be rolled back.
const STEERING_FIX = process.env.PEREGRINE_STEERING_FIX !== "0";

// Rule 2 used to say "VERIFY with measured output" as a mandatory loop step, while
// ~/projects/AGENTS.md says "Do not verify the binary timestamp moved after a build…
// theatre, not verification". Both were imperative, in the same prompt, and the agent
// had to pick one. It picked the harness, and re-ran gates whose inputs had not
// changed. Rule 3 used to demand "test and clippy counts" from every task, which on a
// docs task produced "clippy: N/A — stated rather than invented": filler that reads as
// evidence, and which is why a correct agent ends up hedging. Rule 4 said "never
// idle", leaving no state for "finished, nothing changed" — so a turn always had to
// manufacture motion. The completion contract now comes from the task's own DoD.

/**
 * W45 context plane: the retrieved, headroom-sized pack for this prompt, from the ONE harness
 * context entrypoint (`<harness> context --task`; the binary is `intent` by default, and it
 * recalls memories and doc sections from memoryfold-mcp).
 * A failure injects nothing and says so on stderr: never a pack that claims retrieval ran.
 *
 * The warning is emitted once per session. A host whose harness build has no `context`
 * subcommand would otherwise print the same line on every turn, which is noise that trains
 * the agent to ignore stderr.
 */
let contextPackWarned = false;
async function contextPack(prompt: string): Promise<string> {
	if (!prompt.trim()) return "";
	try {
		const { stdout } = await execFileP(HARNESS_BIN, ["context", "--task", prompt], {
			maxBuffer: 1024 * 1024,
			timeout: 5000,
		});
		return stdout;
	} catch (err) {
		if (!contextPackWarned) {
			contextPackWarned = true;
			process.stderr.write(`peregrine-governance: no context pack (${(err as Error).message.split("\n")[0]})\n`);
		}
		return "";
	}
}

let boundTask: string | null = null;

function sessionIdOf(ctx: unknown): string | null {
	try {
		const manager = (ctx as { sessionManager?: { getSessionId?: () => string } })?.sessionManager;
		return manager?.getSessionId?.() ?? null;
	} catch {
		return null;
	}
}

interface BindingAnswer {
	bound: boolean;
	task?: string;
	verified?: boolean;
	dod?: boolean;
}

/**
 * The binding is the hook's now (Operately item 653: the adapter's rules are Rust).
 * `telos-hook harness binding` reads the session-keyed record and `harness bind` verifies the
 * task against Operately and writes it, so the adapter keeps no record of its own: the file it
 * used to write by hand is the same file, read and written by the hook.
 */
function readBinding(ctx: unknown): BindingAnswer {
	try {
		const out = execFileSync(
			TELOS_HOOK_BIN,
			["harness", "binding", "--session", sessionIdOf(ctx) ?? ""],
			{ encoding: "utf8", timeout: 2000 },
		);
		return JSON.parse(out) as BindingAnswer;
	} catch {
		return { bound: false };
	}
}

function bindTask(task: string, ctx: unknown, unverified = false): { ok: boolean; text: string } {
	const args = [
		"harness",
		"bind",
		"--task",
		task,
		"--session",
		sessionIdOf(ctx) ?? "",
		"--cwd",
		String((ctx as { cwd?: string })?.cwd ?? process.cwd()),
	];
	if (unverified) args.push("--unverified");
	try {
		return { ok: true, text: execFileSync(TELOS_HOOK_BIN, args, { encoding: "utf8", timeout: 10000 }).trim() };
	} catch (err) {
		const e = err as { stdout?: string; stderr?: string };
		const text = `${e.stderr ?? ""}${e.stdout ?? ""}`.trim();
		return { ok: false, text: text || String(err) };
	}
}

/** A verdict from the policy seam: the seam's answer, in its own words. */
type SeamVerdict = { decision: "allow" | "deny"; reason?: string };

/**
 * Parse the seam's answer. The seam answers with one JSON object on stdout:
 * `{"decision":"allow"|"deny","reason":"..."}`. Anything else — usage text from an older
 * binary that has no `harness check`, a partial write, a log line — is NOT a verdict.
 */
function parseSeamVerdict(stdout: string): SeamVerdict | null {
	try {
		const parsed = JSON.parse(stdout) as { decision?: string; reason?: string };
		if (parsed.decision === "allow" || parsed.decision === "deny") {
			return { decision: parsed.decision, reason: parsed.reason };
		}
	} catch {
		// not JSON: the seam did not answer with a verdict
	}
	return null;
}

/**
 * Ask the policy seam what to do with one tool call.
 *
 * The seam is `telos-hook harness pi-floor --tool <T> --input <json>` (the binary is
 * PEREGRINE_HARNESS_BIN / TELOS_HARNESS_BIN, legacy INTENT_HARNESS_BIN; default `intent`). It
 * answers `{"decision":"allow"|"deny","reason":"..."}` and — as of the read floor — **exits 2 on a
 * deny**.
 *
 * That exit code is the whole reason this function looks at the error: `execFile` rejects on a
 * non-zero exit, so a refusal arrived as a thrown error and was swallowed into "no answer", which
 * is an ALLOW. A refusal that the seam expressed must never be turned into an allow.
 *
 * The three outcomes, kept apart:
 *   - a **deny verdict**, wherever it arrives (exit 0 or exit 2), is a deny;
 *   - an **allow verdict** on exit 0 is an allow;
 *   - the binary is **absent** (spawn failure) or cannot answer at all (an older binary without
 *     `harness pi-floor`, a crash) returns `null`; a **timeout** is not in that set: it is a
 *     refusal with the cause recorded, because no verdict is not an allow.
 *
 * Only an expressed refusal is treated as a refusal, except a seam that ran out of time: a
 * timeout means the floors did not finish judging, and allowing the call would be the fail-open
 * the review named.
 */
async function policySeam(tool: string, input: unknown): Promise<SeamVerdict | null> {
	const argv = [
		"harness",
		"pi-floor",
		"--tool",
		tool,
		"--input",
		JSON.stringify(input),
	];
	try {
		const { stdout } = await execFileP(SEAM_BIN, argv, {
			maxBuffer: 1024 * 1024,
			timeout: 5000,
		});
		// Exit 0: the seam answered. A deny here is a deny; an allow is an allow; no verdict at all
		// means it could not answer (an older binary, say) and the built-in rules decide.
		return parseSeamVerdict(stdout);
	} catch (err) {
		const e = err as { code?: number | string; signal?: string; stdout?: string; killed?: boolean };
		// The seam RAN and refused: the verdict is on stdout even though the exit code is
		// non-zero. Reading it is the point — a refusal that arrives as a thrown error is still a
		// refusal.
		const verdict = parseSeamVerdict(e.stdout ?? "");
		if (verdict?.decision === "deny") return verdict;
		if (e.killed || e.signal === "SIGTERM" || e.code === "ETIMEDOUT") {
			const detail = "the harness seam did not answer within 5000 ms; refused fail-closed (no verdict is not an allow)";
			recordSeamRefusal("timeout", detail, tool);
			return { decision: "deny", reason: detail };
		}
		// The binary is absent, or it could not answer (spawn failure, crash): no verdict was
		// expressed and nothing is refused here.
		return null;
	}
}

/**
 * The refusal record of a seam that could not answer: one JSONL line at the path the hook's own
 * records use, best effort (the refusal stands whatever the log does).
 */
function recordSeamRefusal(class_: string, detail: string, tool: string): void {
	try {
		const path =
			process.env.TELOS_AUDIT_PATH ??
			(process.env.XDG_STATE_HOME
				? `${process.env.XDG_STATE_HOME}/telos/audit.jsonl`
				: `${process.env.HOME ?? ""}/.local/state/telos/audit.jsonl`);
		const line = JSON.stringify({
			ts: Math.floor(Date.now() / 1000),
			rule: "harness-seam",
			tag: "[harness-seam]",
			class: class_,
			detail,
			tool,
			lane: process.env.TELOS_LANE ?? "",
			item: process.env.TELOS_TASK_ID ?? "",
		});
		mkdirSync(path.slice(0, path.lastIndexOf("/")), { recursive: true });
		appendFileSync(path, `${line}\n`);
	} catch {
		/* the record is best effort; the refusal stands */
	}
}

export default function (pi: ExtensionAPI) {
	pi.registerTool({
		name: "bind_task",
		label: "Bind Operately task",
		description:
			"Bind this session to the Operately task you are working on (required before any edit, write or mutating command). " +
			"Use the task id from your brief, or claim a ready task in your space with operately_call list_tasks first.",
		parameters: Type.Object({ task_id: Type.String({ description: "Operately task id, e.g. zdr-provisioning-webfold-B6lhbWoHxvApKo04MKZOlX" }) }),
		async execute(_id, params, _signal, _onUpdate, ctx) {
			const id = String(params.task_id ?? "").trim();
			if (!TASK_ID_RE.test(id)) {
				return { content: [{ type: "text" as const, text: `not an Operately task id: ${id}` }], details: { bound: false } };
			}
			// The verification against Operately and the session-keyed record are the hook's.
			const answer = bindTask(id, ctx);
			if (!answer.ok) {
				return { content: [{ type: "text" as const, text: `NOT bound: ${answer.text}` }], details: { bound: false } };
			}
			boundTask = id;
			return { content: [{ type: "text" as const, text: `bound to Operately task ${id}; every commit and completion claim must reference it.` }], details: { bound: true, task: id } };
		},
	});

/// The CONTEXT block, rendered by telos, not here.
///
/// This collects two numbers and pastes back what `telos-hook context-line` prints. It formats
/// nothing: the room in tool calls, the "you cannot run out of context mid-task" sentence and the
/// compaction count are telos's words, so every runtime (Pi, Claude Code, Codex) reads the same text
/// and a change to it is one change in Rust. If the binary is missing the block is empty - no
/// TypeScript fallback, by the law in AGENTS.md.

/// The operating rules and the steering rules, rendered by telos.
///
/// They were prose in this file until 2026-11-26, which is exactly the drift the law exists to stop:
/// the same words had to be kept equal by hand across Pi, Claude Code and Codex. The text lives in
/// `telos-hook rules`; this collects the bound task and pastes back stdout. Empty when the binary is
/// missing - no TypeScript fallback.
function rulesBlock(boundTask: string | null): string {
	try {
		const args = ["rules"];
		if (boundTask) args.push("--bound-task", boundTask);
		return execFileSync(TELOS_HOOK_BIN, args, { encoding: "utf8", timeout: 2000 }).trimEnd();
	} catch {
		return "";
	}
}

function contextLine(ctx: {
	getContextUsage?: () => { tokens: number | null; contextWindow: number; percent: number | null } | undefined;
}): string {
	try {
		const usage = ctx.getContextUsage?.();
		const args = ["context-line"];
		if (usage?.tokens) args.push("--tokens", String(usage.tokens));
		if (usage?.contextWindow) args.push("--window", String(usage.contextWindow));
		return execFileSync(TELOS_HOOK_BIN, args, { encoding: "utf8", timeout: 2000 }).trimEnd();
	} catch {
		// Missing binary or a failed call: append nothing rather than invent a line.
		return "";
	}
}


	pi.on("before_agent_start", async (event, ctx) => {
		const current = readBinding(ctx);
		boundTask = current.bound ? (current.task ?? null) : null;
		if (!boundTask) {
			const m = event.prompt.match(TASK_ID_RE) ?? event.systemPrompt.match(TASK_ID_RE);
			if (m) {
				// Auto-bind from the brief; the Operately verification happens when it is bound.
				if (bindTask(m[0], ctx, true).ok) boundTask = m[0];
			}
		}
		const ctxLine = STEERING_FIX ? contextLine(ctx) : "";

		const pack = await contextPack(event.prompt);
		const rules = rulesBlock(boundTask);
		return { systemPrompt: `${event.systemPrompt}\n${rules}\n${ctxLine}\n${pack}` };
	});

	pi.on("tool_call", async (event, ctx) => {
		const cwd = ctx.cwd ?? process.cwd();
		const tool = event.toolName as string;
		const input = (event.input ?? {}) as Record<string, unknown>;

		// Every rule - the task binding, the write boundary, the lane, commit and completion
		// claims, the destructive half and the model pool - is the hook's (`harness pi-floor`).
		// The adapter carries no rule of its own: it passes the session and the cwd and obeys.
		const seam = await policySeam(tool, { ...input, session_id: sessionIdOf(ctx), cwd });
		if (seam?.decision === "deny") return { block: true, reason: `peregrine harness: ${seam.reason ?? "denied by policy"}` };
		return undefined;
	});

	// The post-tool seam (telos docs/OUTPUT-REDACTION.md, "Harness wiring"): every tool result passes through
	// `telos-hook post-tool` before the model's next request is built and before the transcript writer sees it.
	// The envelope carries every string field the event has (`result`, `details`); the hook redacts every string
	// leaf and answers with the same envelope plus a `redactions` count. Replacing `content` without returning
	// `structuredContent` drops the structured content (it may no longer match), which is the fail-closed direction.
	//
	// There is no pass-through case, and the fail-closed path covers EVERYTHING that can go wrong: the spawn, the
	// exit status, the stdout read, the JSON parse and the shape of the answer. pi's runner logs a handler that
	// throws and leaves the result UNMODIFIED, so a handler that throws after the hook answered fails open - the
	// installed 2026-12-13 telos-hook, asked for `post-tool`, prints usage on stderr and exits 0 with nothing on
	// stdout, and against it a handler that parsed outside its try passed the unredacted result through (item 637
	// review, G1, measured 5 of 5). Here any of {the hook absent, a non-zero exit, empty stdout, non-JSON stdout,
	// JSON without the redaction fields, a timeout} REPLACES the result with the refusal marker and records one
	// line naming the cause; the tool result never reaches the model unredacted. The same body is telos's
	// reference extension (telos-hook/tests/fixtures/pi-profile/extensions/telos-post-tool-seam/index.ts) and is
	// proven on a scratch Pi profile by tests/peregrine-governance/post-tool-seam.test.ts, failure modes included.
	pi.on("tool_result", async (event, ctx) => {
		const envelope = {
			tool_name: event.toolName,
			tool_call_id: event.toolCallId,
			is_error: event.isError,
			result: event.content,
			details: event.details,
		};
		// Everything that can fail is inside this path: the spawn, the exit status, the stdout read, the parse, the
		// shape. The cause is classified from spawnSync's RESULT (error, status, signal, stdout): the child's own
		// errors never throw, and a hook that exits before reading the payload (the installed 2026-12-13 hook, which
		// has no post-tool phase) is reported by what it did - empty answer, exit 0 - not by the EPIPE on our write.
		let cause: { class: string; detail: string } | undefined;
		let answer: { result?: unknown; details?: unknown } | undefined;
		const r = spawnSync(TELOS_HOOK_BIN, ["post-tool"], {
			input: JSON.stringify(envelope),
			encoding: "utf8",
			timeout: 5000,
			maxBuffer: 16 * 1024 * 1024,
			signal: ctx.signal,
		});
		const out = typeof r.stdout === "string" ? r.stdout : "";
		const unread = r.error && (r.error as NodeJS.ErrnoException).code === "EPIPE" ? " (it read none of the payload)" : "";
		if (r.error && (r.error as NodeJS.ErrnoException).code === "ENOENT") {
			cause = { class: "hook-absent", detail: `${TELOS_HOOK_BIN} is not on this host` };
		} else if (ctx.signal?.aborted) {
			cause = { class: "hook-aborted", detail: "the call was aborted while the hook ran" };
		} else if ((r.error && (r.error as NodeJS.ErrnoException).code === "ETIMEDOUT") || r.signal === "SIGTERM") {
			cause = { class: "hook-timeout", detail: `${TELOS_HOOK_BIN} did not answer within 5000 ms and was killed` };
		} else if (r.status === null || r.status === undefined) {
			cause = { class: "hook-failed", detail: `${TELOS_HOOK_BIN} did not run: ${String(r.error?.message ?? "no exit status").slice(0, 120)}` };
		} else if (r.status !== 0) {
			cause = { class: `hook-exit-${r.status}`, detail: `${TELOS_HOOK_BIN} exited ${r.status}${unread}` };
		} else if (out.trim() === "") {
			cause = { class: "hook-empty", detail: `${TELOS_HOOK_BIN} exited 0 with an empty answer${unread}` };
		} else {
			let parsed: unknown;
			try {
				parsed = JSON.parse(out);
			} catch (err) {
				parsed = undefined;
				cause = { class: "hook-non-json", detail: `${TELOS_HOOK_BIN} exited 0 with a non-JSON answer: ${(err instanceof Error ? err.message : String(err)).slice(0, 120)}` };
			}
			if (parsed !== undefined) {
				const record_ = parsed as Record<string, unknown>;
				if (parsed === null || typeof parsed !== "object" || !("result" in record_) || typeof record_.redactions !== "number") {
					cause = { class: "hook-no-fields", detail: `${TELOS_HOOK_BIN} exited 0 with a JSON answer that is not a redaction envelope (result, redactions)` };
				} else {
					answer = record_ as { result?: unknown; details?: unknown };
				}
			}
		}
		if (cause || !answer) {
			const c = cause ?? { class: "hook-no-fields", detail: "no answer" };
			recordRedactionRefusal(c.class, c.detail, event.toolName);
			return { content: [{ type: "text", text: `[REDACTED] the tool result could not be redacted: ${c.detail}` }] };
		}
		return { content: answer.result, details: answer.details };
	});
}

/**
 * The refusal record of the post-tool seam: one JSONL line at the path the hook's own records use, best effort
 * (never thrown: the marker is the floor, the record is for the count).
 */
function recordRedactionRefusal(class_: string, detail: string, tool: string): void {
	try {
		const path =
			process.env.TELOS_AUDIT_PATH ??
			(process.env.XDG_STATE_HOME
				? `${process.env.XDG_STATE_HOME}/telos/audit.jsonl`
				: `${process.env.HOME ?? ""}/.local/state/telos/audit.jsonl`);
		const line = JSON.stringify({
			ts: Math.floor(Date.now() / 1000),
			rule: "output-redaction",
			tag: "[output-redaction]",
			class: class_,
			detail,
			tool,
			lane: process.env.TELOS_LANE ?? "",
			item: process.env.TELOS_TASK_ID ?? "",
			policy: { source: "unknown", note: "the hook did not answer a redaction; the policy in force was not read" },
		});
		mkdirSync(path.slice(0, path.lastIndexOf("/")), { recursive: true });
		appendFileSync(path, `${line}\n`);
	} catch {
		/* the record is best effort; the marker is the floor */
	}
}
