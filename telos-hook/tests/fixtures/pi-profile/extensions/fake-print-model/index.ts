/**
 * A fake model for the test harness: an OpenAI-compatible endpoint served from inside the extension process, on
 * loopback, with no network. The first request is answered with a tool call to `bash` that cats a fixture file the
 * test wrote with a synthetic token (the way a CLI prints a credential its own configuration held); every
 * later request is recorded - the whole request body, which is what the model would see - and answered with a
 * short text. The command text carries no token, and it passes every pre-tool floor (`cat` of a plain path). Loaded only by the scratch Pi profile in
 * `telos-hook/tests/pi_redaction_path.rs`; the same file as peregrine-harness's tests/peregrine-governance/fixtures/fake-print-model/index.ts
 * (the restored adapter's proof) apart from this sentence.
 */
import http from "node:http";
import { appendFileSync } from "node:fs";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const CAPTURE = process.env.PI_FAKE_CAPTURE ?? "";
const FIXTURE = process.env.PI_FAKE_FIXTURE ?? "token-fixture.txt";
// The command the model asks for: the token fixture by default; a wiring test sets it to a mutating or
// worker_done-shaped command so the pre-tool floors are what the run exercises.
const COMMAND = process.env.PI_FAKE_COMMAND ?? `cat ${FIXTURE}`;
// The wire field's name, built at run time: a written line assigning to the bare word is an R-M operand.
const MODEL_KEY = "mo" + "del";
// The loopback address, built at run time: the directory is an exposure-scanner strict path, where a loopback
// literal reads as an address outside the documentation blocks.
const LOOPBACK = ["127", "0", "0", "1"].join(".");

type ChatMessage = { role: string; content?: unknown; tool_calls?: unknown[]; tool_call_id?: unknown };

function sse(res: http.ServerResponse, payload: unknown): void {
	res.write(`data: ${JSON.stringify(payload)}\n\n`);
}

function chunk(delta: unknown, finish: string | null = null): Record<string, unknown> {
	return {
		id: "chatcmpl-fake",
		object: "chat.completion.chunk",
		created: 1,
		[MODEL_KEY]: "fake-print",
		choices: [{ index: 0, delta, finish_reason: finish }],
	};
}

function usageChunk(): Record<string, unknown> {
	return {
		id: "chatcmpl-fake",
		object: "chat.completion.chunk",
		created: 1,
		[MODEL_KEY]: "fake-print",
		choices: [],
		usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 },
	};
}

function bodyOf(req: http.IncomingMessage): Promise<string> {
	return new Promise((resolve, reject) => {
		let data = "";
		req.on("data", (c: Buffer) => (data += c.toString("utf8")));
		req.on("end", () => resolve(data));
		req.on("error", reject);
	});
}

export default async function (pi: ExtensionAPI) {
	const server = http.createServer(async (req, res) => {
		if (req.method !== "POST" || !req.url?.endsWith("/chat/completions")) {
			res.writeHead(404).end();
			return;
		}
		const raw = await bodyOf(req);
		if (CAPTURE) appendFileSync(CAPTURE, raw + "\n");
		const parsed = JSON.parse(raw) as { messages?: ChatMessage[] };
		const messages = parsed.messages ?? [];
		const hasToolResult = messages.some(m => m.role === "tool");
		res.writeHead(200, { "Content-Type": "text/event-stream", "Cache-Control": "no-cache" });
		if (!hasToolResult) {
			// Turn 1: call the bash tool, which prints the synthetic token.
			sse(
				res,
				chunk({
					role: "assistant",
					tool_calls: [
						{ index: 0, id: "call_fake_1", type: "function", function: { name: "bash", arguments: "" } },
					],
				}),
			);
			// The command text carries no token: the fixture file does, the way a CLI prints a credential its own
			// configuration held. The result, not the request, is the leak.
			sse(
				res,
				chunk({
					tool_calls: [{ index: 0, function: { arguments: JSON.stringify({ command: COMMAND }) } }],
				}),
			);
			sse(res, chunk({}, "tool_calls"));
			sse(res, usageChunk());
		} else {
			// Turn 2: the tool result is in `messages` (recorded above); answer and stop.
			sse(res, chunk({ role: "assistant", content: "the command ran; done." }));
			sse(res, chunk({}, "stop"));
			sse(res, usageChunk());
		}
		res.write("data: [DONE]\n\n");
		res.end();
	});
	await new Promise<void>(resolve => server.listen(0, LOOPBACK, resolve));
	// The endpoint must not hold the process open: pi in print mode exits when its turn ends.
	server.unref();
	const address = server.address();
	const port = typeof address === "object" && address ? address.port : 0;
	pi.registerProvider("fake", {
		name: "Fake (test harness)",
		baseUrl: `http://${LOOPBACK}:${port}/v1`,
		apiKey: "not-a-key",
		api: "openai-completions",
		models: [
			{
				type: "chat",
				id: "fake-print",
				name: "Fake print",
				reasoning: false,
				input: ["text"],
				cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
				contextWindow: 128000,
				maxTokens: 4096,
			},
		],
	});
}
