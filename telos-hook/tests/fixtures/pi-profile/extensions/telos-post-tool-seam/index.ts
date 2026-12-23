/**
 * The post-tool seam for Pi: the ONE handler the peregrine-governance adapter owes `telos-hook post-tool`
 * (docs/OUTPUT-REDACTION.md, "Harness wiring"). This file is the specification of that handler and the test
 * harness's copy of it: a scratch Pi profile loads it (`telos-hook/tests/pi_redaction_path.rs`), never the
 * owner's installed adapter. The DEPLOYED form is the adapter's restored source,
 * peregrine-harness's extensions/peregrine-governance/index.ts (webfold-ai/peregrine-harness#114), whose
 * `tool_result` handler is this one, line for line.
 *
 * Every tool result passes through `telos-hook post-tool` before the model's next request is built and before
 * the transcript writer sees it. The envelope carries every string field the event has (`result`, `details`);
 * the hook redacts every string leaf and answers with the same envelope plus a `redactions` count. Replacing
 * `content` without returning `structuredContent` drops the structured content (it may no longer match), which
 * is the fail-closed direction.
 *
 * There is no pass-through case, and the fail-closed path covers EVERYTHING that can go wrong: the spawn, the exit
 * status, the stdout read, the JSON parse and the shape of the answer. pi's runner logs a handler that throws and
 * leaves the result UNMODIFIED, so a handler that throws after the hook answered fails open - the installed
 * 2026-12-13 telos-hook, asked for `post-tool`, prints usage on stderr and exits 0 with nothing on stdout, and
 * against it a handler that parsed outside its try passed the unredacted result through (item 637 review, G1,
 * measured 5 of 5). Here any of {the hook absent, a non-zero exit, empty stdout, non-JSON stdout, JSON without
 * the redaction fields, a timeout} REPLACES the result with the refusal marker and records one line naming the
 * cause; the tool result never reaches the model unredacted.
 */

import { appendFileSync, mkdirSync } from "node:fs";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { spawnSync } from "node:child_process";

const HOOK = process.env.TELOS_HOOK_BIN ?? "telos-hook";
const MARKER = "[REDACTED]";

/** The refusal record's path, resolved as the hook resolves it; best effort, never thrown. */
function recordRedactionRefusal(class_: string, detail: string, tool: string): void {
	try {
		// The record's path is the harness's own state root (item 824 S2): no caller selects it. The real hook
		// resolves it from TELOS_HARNESS_DIR, else the passwd home of the uid it runs as; this stand-in follows
		// the first and the fixture HOME for the second.
		const path = process.env.TELOS_HARNESS_DIR
			? `${process.env.TELOS_HARNESS_DIR}/audit.jsonl`
			: `${process.env.HOME ?? ""}/.local/state/telos/harness/audit.jsonl`;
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

export default function (pi: ExtensionAPI) {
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
		const r = spawnSync(HOOK, ["post-tool"], {
			input: JSON.stringify(envelope),
			encoding: "utf8",
			timeout: 5000,
			maxBuffer: 16 * 1024 * 1024,
			signal: ctx.signal,
		});
		const out = typeof r.stdout === "string" ? r.stdout : "";
		const unread = r.error && (r.error as NodeJS.ErrnoException).code === "EPIPE" ? " (it read none of the payload)" : "";
		if (r.error && (r.error as NodeJS.ErrnoException).code === "ENOENT") {
			cause = { class: "hook-absent", detail: `${HOOK} is not on this host` };
		} else if (ctx.signal?.aborted) {
			cause = { class: "hook-aborted", detail: "the call was aborted while the hook ran" };
		} else if ((r.error && (r.error as NodeJS.ErrnoException).code === "ETIMEDOUT") || r.signal === "SIGTERM") {
			cause = { class: "hook-timeout", detail: `${HOOK} did not answer within 5000 ms and was killed` };
		} else if (r.status === null || r.status === undefined) {
			cause = { class: "hook-failed", detail: `${HOOK} did not run: ${String(r.error?.message ?? "no exit status").slice(0, 120)}` };
		} else if (r.status !== 0) {
			cause = { class: `hook-exit-${r.status}`, detail: `${HOOK} exited ${r.status}${unread}` };
		} else if (out.trim() === "") {
			cause = { class: "hook-empty", detail: `${HOOK} exited 0 with an empty answer${unread}` };
		} else {
			let parsed: unknown;
			try {
				parsed = JSON.parse(out);
			} catch (err) {
				parsed = undefined;
				cause = { class: "hook-non-json", detail: `${HOOK} exited 0 with a non-JSON answer: ${(err instanceof Error ? err.message : String(err)).slice(0, 120)}` };
			}
			if (parsed !== undefined) {
				const record_ = parsed as Record<string, unknown>;
				if (parsed === null || typeof parsed !== "object" || !("result" in record_) || typeof record_.redactions !== "number") {
					cause = { class: "hook-no-fields", detail: `${HOOK} exited 0 with a JSON answer that is not a redaction envelope (result, redactions)` };
				} else {
					answer = record_ as { result?: unknown; details?: unknown };
				}
			}
		}
		if (cause || !answer) {
			const c = cause ?? { class: "hook-no-fields", detail: "no answer" };
			recordRedactionRefusal(c.class, c.detail, event.toolName);
			return { content: [{ type: "text", text: `${MARKER} the tool result could not be redacted: ${c.detail}` }] };
		}
		return { content: answer.result, details: answer.details };
	});
}
