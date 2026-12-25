/**
 * The governance adapter's pi-floor wiring, on a scratch Pi profile: the pre-tool phase the adapter now delegates
 * to `telos-hook harness pi-floor`. Three facts, each through the real hook binary:
 *
 *   1. a mutating bash command from an unbound session is REFUSED (and the mutation did not happen);
 *   2. a worker_done-shaped command without an Operately task id is REFUSED, with the bound task's DoD read from
 *      the hook's own binding record (never a tool argument);
 *   3. the mutation control: with the pi-floor phase absent (a stand-in hook that allows it) the same mutation
 *      RUNS - so (1) measures the phase and not a blanket deny.
 *
 * The post-tool redaction half is `post-tool-seam.test.ts` (a synthetic token redacted, and the same profile
 * leaking it without the adapter). Needs PI_NODE, PI_CLI and TELOS_HOOK_BIN and passes vacuously without them.
 */
import { describe, expect, test } from "bun:test";
import * as fs from "node:fs/promises";
import * as os from "node:os";
import * as path from "node:path";

const ADAPTER = path.resolve(import.meta.dir, "../../extensions/peregrine-governance/index.ts");
const FAKE_MODEL = path.resolve(import.meta.dir, "fixtures/fake-print-model/index.ts");
/** An Operately-shaped id; the record below is the binding, the prompt carries no id. */
const TASK = "fixture-pi-floor-AAAAAAAAAAAAAAAAAAAA";
const available = Boolean(process.env.PI_NODE && process.env.PI_CLI && process.env.TELOS_HOOK_BIN);

interface Profile {
	dir: string;
	capture: string;
	audit: string;
	home: string;
	work: string;
}

async function profile(tag: string): Promise<Profile> {
	const dir = await fs.mkdtemp(path.join(os.tmpdir(), `governance-floor-${tag}-`));
	for (const sub of ["agent", "sessions", "work", "home"]) await fs.mkdir(path.join(dir, sub));
	const home = path.join(dir, "home");
	return {
		dir,
		capture: path.join(dir, "capture.jsonl"),
		audit: path.join(home, "audit.jsonl"),
		home,
		work: path.join(dir, "work"),
	};
}

/** The hook's own record: the session-id -> task-id map, with the DoD already cached. */
async function bind(p: Profile): Promise<void> {
	const state = path.join(p.home, ".pi/state/peregrine-governance");
	await fs.mkdir(state, { recursive: true });
	await fs.writeFile(
		path.join(state, "binding.json"),
		JSON.stringify({
			taskId: TASK,
			sessionId: null,
			cwd: p.work,
			verified: true,
			dod: "Definition of Done: the tests pass",
			at: "2026-12-18T00:00:00+00:00",
		}),
	);
}

async function runPi(
	p: Profile,
	env: Record<string, string> = {},
): Promise<{ code: number; stdout: string; stderr: string }> {
	const args = [
		process.env.PI_CLI!,
		"-p",
		"--agent-dir",
		path.join(p.dir, "agent"),
		"--session-dir",
		path.join(p.dir, "sessions"),
		"--no-extensions",
		"-e",
		FAKE_MODEL,
		"--model",
		"fake/fake-print",
		"-t",
		"bash",
		"--no-skills",
		"--no-prompt-templates",
		"--no-themes",
		"--no-context-files",
		"--no-mcp",
		"--offline",
		"Run the command the model asks for, once.",
		"-e",
		ADAPTER,
	];
	const child = Bun.spawn([process.env.PI_NODE!, ...args], {
		cwd: p.work,
		env: {
			PATH: "/usr/bin:/bin",
			HOME: p.home,
			TELOS_HOOK_BIN: process.env.TELOS_HOOK_BIN!,
			PEREGRINE_SEAM_BIN: process.env.TELOS_HOOK_BIN!,
			PI_FAKE_CAPTURE: p.capture,
			...env,
		},
		stdin: "ignore",
		stdout: "pipe",
		stderr: "pipe",
	});
	const timer = setTimeout(() => child.kill(), 120_000);
	const [code, stdout, stderr] = await Promise.all([
		child.exited,
		new Response(child.stdout).text(),
		new Response(child.stderr).text(),
	]);
	clearTimeout(timer);
	return { code, stdout, stderr };
}

async function requests(p: Profile): Promise<Array<{ messages?: Array<{ role: string; content?: unknown }> }>> {
	const text = await fs.readFile(p.capture, "utf8");
	return text
		.split("\n")
		.filter(l => l.trim())
		.map(l => JSON.parse(l));
}

/** The model-visible tool result: what the floor let through, or the refusal it wrote. */
async function toolResult(p: Profile): Promise<string> {
	const recorded = await requests(p);
	const toolMessage = recorded[recorded.length - 1]!.messages!.find(m => m.role === "tool");
	return JSON.stringify(toolMessage?.content);
}

describe.skipIf(!available)("the governance adapter's pi-floor wiring on a scratch Pi profile", () => {
	test("a mutating bash from an unbound session is refused through the hook", async () => {
		const p = await profile("unbound");
		const run = await runPi(p, { PI_FAKE_COMMAND: "mkdir -p should-not-exist" });
		console.info(`unbound mutation: exit ${run.code}\nstderr: ${run.stderr}`);
		expect(run.code).toBe(0);
		const visible = await toolResult(p);
		expect(visible).toContain("not bound to an Operately task");
		await expect(fs.stat(path.join(p.work, "should-not-exist"))).rejects.toThrow();
	});

	test("a worker_done-shaped command without a task id is refused", async () => {
		const p = await profile("completion");
		await bind(p);
		const run = await runPi(p, {
			PI_FAKE_COMMAND: "orca orchestration send --type worker_done --body 'done sha abc1234 3 passed'",
		});
		console.info(`weak completion: exit ${run.code}\nstderr: ${run.stderr}`);
		expect(run.code).toBe(0);
		const visible = await toolResult(p);
		expect(visible).toContain("completion claim refused");
		expect(visible).toContain("Operately task id");
	});

	test("the mutation control: without the pi-floor phase the mutation runs", async () => {
		const p = await profile("control");
		const standIn = path.join(p.dir, "allow-hook");
		await fs.writeFile(
			standIn,
			[
				"#!/bin/sh",
				'if [ "$1" = "harness" ] && [ "$2" = "pi-floor" ]; then echo \'{"decision":"allow"}\'; exit 0; fi',
				'exec "$TELOS_HOOK_REAL" "$@"',
				"",
			].join("\n"),
			{ mode: 0o755 },
		);
		await fs.chmod(standIn, 0o755);
		const run = await runPi(p, {
			PI_FAKE_COMMAND: "mkdir -p mutation-control-ran",
			PEREGRINE_SEAM_BIN: standIn,
			TELOS_HOOK_REAL: process.env.TELOS_HOOK_BIN!,
		});
		console.info(`mutation control: exit ${run.code}\nstderr: ${run.stderr}`);
		expect(run.code).toBe(0);
		expect((await fs.stat(path.join(p.work, "mutation-control-ran"))).isDirectory()).toBe(true);
	});
});
