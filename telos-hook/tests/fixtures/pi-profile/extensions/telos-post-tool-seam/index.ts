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
 * is the fail-closed direction: nothing unredacted survives.
 *
 * There is no pass-through case: a hook that cannot run, cannot be read, or exits non-zero destroys the result
 * and says why, exactly as the hook's own unreadable-input path does.
 */
import { execFileSync } from "node:child_process";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const HOOK = process.env.TELOS_HOOK_BIN ?? "telos-hook";

export default function (pi: ExtensionAPI) {
	pi.on("tool_result", async (event, ctx) => {
		const envelope = {
			tool_name: event.toolName,
			tool_call_id: event.toolCallId,
			is_error: event.isError,
			result: event.content,
			details: event.details,
		};
		let out: string;
		try {
			out = execFileSync(HOOK, ["post-tool"], {
				input: JSON.stringify(envelope),
				encoding: "utf8",
				timeout: 5000,
				maxBuffer: 16 * 1024 * 1024,
				signal: ctx.signal,
			});
		} catch (err) {
			const reason = err instanceof Error ? err.message : String(err);
			return { content: [{ type: "text", text: `[REDACTED] the tool result could not be redacted: ${reason}` }] };
		}
		const redacted = JSON.parse(out) as { result?: unknown; details?: unknown };
		return { content: redacted.result, details: redacted.details };
	});
}
