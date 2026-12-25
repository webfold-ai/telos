/**
 * The governance adapter's post-tool redaction seam, on a scratch Pi profile: the adapter loads, and a synthetic
 * token a tool prints is redacted in the model-visible result and in the transcript; without the adapter the same
 * profile leaks it (the mutation control). The contract: a credential printed by a CLI never reaches a model's
 * context or a session transcript (telos docs/OUTPUT-REDACTION.md). If the handler regresses, a token printed by
 * any tool a Pi agent runs lands in the session file and in the next request, which is what these assertions catch.
 *
 * Needs three binaries and says so (and passes vacuously) without them, so the suite stays green on a host without
 * them: PI_NODE (a node >= 22.19), PI_CLI (the Pi package's dist/bundle/cli.js) and TELOS_HOOK_BIN (the telos-hook
 * binary; its `post-tool` is the seam). PEREGRINE_SEAM_BIN, the adapter's own seam for `harness check`, is set to
 * the same binary. Nothing of the owner's profile is read: a temporary agent dir, a temporary session dir, a
 * temporary HOME.
 *
 * The handler FAILS CLOSED (item 637 review, G1): the spawn, the exit status, the stdout read, the parse and the
 * shape are one path, and any of {hook absent, non-zero exit, empty answer, non-JSON, JSON without the redaction
 * fields, timeout} replaces the result with the marker and writes one record naming the cause. Each mode is a row
 * below, through a stand-in hook that answers `post-tool` one way and hands every other subcommand (`harness
 * check`, the pre-tool floor) to the real binary. The cause is classified from what the hook DID - its exit status
 * and its stdout - never from the error of our own stdin write: a hook that exits before reading the payload (the
 * installed 2026-12-13 telos-hook has no post-tool phase: exit 0, empty stdout) is `hook-empty`, not `hook-failed`.
 */
import { describe, expect, test } from "bun:test";
import { createHash } from "node:crypto";
import * as fs from "node:fs/promises";
import * as os from "node:os";
import * as path from "node:path";

const ADAPTER = path.resolve(import.meta.dir, "../../extensions/peregrine-governance/index.ts");
const FAKE_MODEL = path.resolve(import.meta.dir, "fixtures/fake-print-model/index.ts");
// A synthetic GitHub-shaped token, assembled at run time from two halves so no complete token is ever written down,
// written into a fixture file the fake model's bash call cats (the command text carries no token and passes every
// pre-tool floor: the adapter's own `harness check` refuses printing a secret-named variable, correctly).
const FIXTURE = "token-fixture.txt";
const TOKEN_A = "ghp_";
const TOKEN_B = createHash("sha256").update("peregrine-governance post-tool seam fixture").digest("hex").slice(0, 36);
/** An Operately-shaped id the adapter auto-binds the scratch session to from the prompt (its `bind_task` route). */
const TASK = "fixture-post-tool-seam-AAAAAAAAAAAAAAAAAAAA";
const available = Boolean(process.env.PI_NODE && process.env.PI_CLI && process.env.TELOS_HOOK_BIN);

interface Profile {
	dir: string;
	capture: string;
	audit: string;
}

/** A stand-in hook beside the profile: `post-tool` fails the way the child's `HOOK_MODE` says (it is read at run time, so
 * one script serves every row); anything else goes to the real binary `TELOS_HOOK_REAL` names. */
async function standIn(p: Profile): Promise<string> {
	const file = path.join(p.dir, "stand-in-hook");
	await fs.writeFile(
		file,
		[
			"#!/bin/sh",
			'if [ "$1" = "post-tool" ]; then',
			'  case "$HOOK_MODE" in',
			'  exit-1) cat >/dev/null; echo "boom" >&2; exit 1 ;;',
			'  empty) exit 0 ;;',
			'  garbage) cat >/dev/null; echo "not json at all"; exit 0 ;;',
			"  no-fields) cat >/dev/null; echo '{\"ok\":true}'; exit 0 ;;",
			'  timeout) sleep 30; exit 0 ;;',
			"  esac",
			"fi",
			'exec "$TELOS_HOOK_REAL" "$@"',
			"",
		].join("\n"),
		{ mode: 0o755 },
	);
	await fs.chmod(file, 0o755);
	return file;
}

/** Every audit line the adapter wrote, parsed. */
async function records(p: Profile): Promise<Array<Record<string, unknown>>> {
	const text = await fs.readFile(p.audit, "utf8").catch(() => "");
	return text
		.split("\n")
		.filter(l => l.trim())
		.map(l => JSON.parse(l));
}

/** One fail-closed row: the token is gone from the model-visible result and the transcript, the marker says why, the record names the class. */
async function assertFailClosed(mode: string, class_: string): Promise<void> {
	const p = await profile(`closed-${mode}`);
	const hook = mode === "absent" ? path.join(p.dir, "no-such-hook") : await standIn(p);
	const run = await runPi(p, true, { TELOS_HOOK_BIN: hook, TELOS_HOOK_REAL: process.env.TELOS_HOOK_BIN!, HOOK_MODE: mode, TELOS_AUDIT_PATH: p.audit });
	console.info(`pi with the adapter, the hook failing as ${class_}: exit ${run.code}\nstderr tail: ${run.stderr.slice(-300)}`);
	expect(run.code).toBe(0);
	const token = TOKEN_A + TOKEN_B;
	const recorded = await requests(p);
	const toolMessage = recorded[1]!.messages!.find(m => m.role === "tool");
	const visible = JSON.stringify(toolMessage?.content);
	expect(visible).not.toContain(token);
	expect(visible).toContain("could not be redacted");
	expect(await transcript(p)).not.toContain(token);
	const lines = await records(p);
	expect(lines.length).toBeGreaterThanOrEqual(1);
	expect(lines[0]!.rule).toBe("output-redaction");
	expect(lines[0]!.class).toBe(class_);
}

async function profile(tag: string): Promise<Profile> {
	const dir = await fs.mkdtemp(path.join(os.tmpdir(), `governance-seam-${tag}-`));
	for (const sub of ["agent", "sessions", "work", "home"]) await fs.mkdir(path.join(dir, sub));
	// The file the fake model's bash call cats: a credential a CLI would print from its own configuration.
	await fs.writeFile(path.join(dir, "work", FIXTURE), `TOKEN=${TOKEN_A}${TOKEN_B}\n`);
	return { dir, capture: path.join(dir, "capture.jsonl"), audit: path.join(dir, "home", "audit.jsonl") };
}

/** Run Pi in print mode on the scratch profile; `withAdapter` loads the governance adapter beside the fake model;
 * `env` adds variables to the child's environment (the stand-in hook's). */
async function runPi(
	p: Profile,
	withAdapter: boolean,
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
		`Task ${TASK}: run the command the model asks for, once.`,
	];
	if (withAdapter) args.push("-e", ADAPTER);
	const child = Bun.spawn([process.env.PI_NODE!, ...args], {
		cwd: path.join(p.dir, "work"),
		env: {
			PATH: "/usr/bin:/bin",
			HOME: path.join(p.dir, "home"),
			TELOS_HOOK_BIN: process.env.TELOS_HOOK_BIN!,
			PEREGRINE_SEAM_BIN: process.env.TELOS_HOOK_BIN!,
			PI_FAKE_CAPTURE: p.capture,
			PI_FAKE_FIXTURE: FIXTURE,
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

async function walk(dir: string): Promise<string[]> {
	const out: string[] = [];
	for (const entry of await fs.readdir(dir, { withFileTypes: true })) {
		const full = path.join(dir, entry.name);
		if (entry.isDirectory()) out.push(...(await walk(full)));
		else out.push(full);
	}
	return out;
}

/** Everything Pi wrote under the session directory. */
async function transcript(p: Profile): Promise<string> {
	const files = await walk(path.join(p.dir, "sessions"));
	const parts = await Promise.all(files.map(async f => `${await fs.readFile(f, "utf8")}\n`));
	return parts.join("");
}

/** Every request the fake model received, in order: the whole body, which is what the model would see. */
async function requests(p: Profile): Promise<Array<{ messages?: Array<{ role: string; content?: unknown }> }>> {
	const text = await fs.readFile(p.capture, "utf8");
	return text
		.split("\n")
		.filter(l => l.trim())
		.map(l => JSON.parse(l));
}

describe.skipIf(!available)("the governance adapter's post-tool seam on a scratch Pi profile", () => {
	test("a synthetic token a tool prints is redacted in the model-visible result and in the transcript", async () => {
		const p = await profile("seam");
		const run = await runPi(p, true);
		console.info(`pi with the adapter: exit ${run.code}\nstdout: ${run.stdout}\nstderr: ${run.stderr}`);
		expect(run.code).toBe(0);
		expect(run.stdout).toContain("the command ran");
		const token = TOKEN_A + TOKEN_B;
		const recorded = await requests(p);
		expect(recorded.length).toBe(2);
		const toolMessage = recorded[1]!.messages!.find(m => m.role === "tool");
		const visible = JSON.stringify(toolMessage?.content);
		expect(visible).not.toContain(token);
		expect(visible).toContain("[REDACTED]");
		const written = await transcript(p);
		expect(written.length).toBeGreaterThan(0);
		expect(written.split(token).length - 1).toBe(0);
		expect(written).toContain("[REDACTED]");
	});

	test("a hook that is absent, exits non-zero, answers nothing, garbage or JSON without the fields, or times out: the result is replaced and the record names the cause", async () => {
		const rows: Array<[string, string]> = [
			["absent", "hook-absent"],
			["exit-1", "hook-exit-1"],
			["empty", "hook-empty"],
			["garbage", "hook-non-json"],
			["no-fields", "hook-no-fields"],
			["timeout", "hook-timeout"],
		];
		for (const [mode, class_] of rows) await assertFailClosed(mode, class_);
	}, 180_000);

	test("without the adapter the same profile leaks the token: the mutation control", async () => {
		const p = await profile("control");
		const run = await runPi(p, false);
		console.info(`pi without the adapter: exit ${run.code}\nstderr: ${run.stderr}`);
		expect(run.code).toBe(0);
		const token = TOKEN_A + TOKEN_B;
		const recorded = await requests(p);
		const toolMessage = recorded[1]!.messages!.find(m => m.role === "tool");
		expect(JSON.stringify(toolMessage?.content)).toContain(token);
		expect(await transcript(p)).toContain(token);
	});
});
