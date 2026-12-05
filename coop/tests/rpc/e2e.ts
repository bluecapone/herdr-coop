// End-to-end test of `coop daemon` driving real omp and pi in RPC mode against a fake model
// served here (zero API spend). Run from the repository root:
//   (cd coop && cargo build) && bun coop/tests/rpc/e2e.ts [omp] [pi]
// Needs `omp` and `pi` on PATH. Each host gets a scratch repo, state dir and daemon under $TMPDIR;
// nothing outside them is touched. Exit status 0 when every check passed.
//
// The fake model answers the last message: a tool result -> "tool-done"; "TRIGGER_REPORT" or the
// daemon's continuation prompt -> a bash call `coop report done reported`; "TRIGGER_SLOW<n>" ->
// waits n seconds, then plain text; anything else -> plain text (a turn without a report).
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const COOP_DIR = resolve(import.meta.dir, "../../target/debug");
const MOCK = resolve(import.meta.dir, "mock-provider.ts");
const TURN_SECONDS = 10;

const text = (c: unknown): string =>
	typeof c === "string" ? c : Array.isArray(c) ? c.map((p: { text?: string }) => p.text ?? "").join(" ") : "";
const sse = (delta: object, finish: string) => {
	const chunk = (choices: object[], extra = {}) =>
		`data: ${JSON.stringify({ id: "c1", object: "chat.completion.chunk", created: 0, model: "mock-1", choices, ...extra })}\n\n`;
	const body =
		chunk([{ index: 0, delta: { role: "assistant", ...delta }, finish_reason: null }]) +
		chunk([{ index: 0, delta: {}, finish_reason: finish }]) +
		chunk([], { usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } }) +
		"data: [DONE]\n\n";
	return new Response(body, { headers: { "content-type": "text/event-stream" } });
};

const server = Bun.serve({
	port: 0,
	hostname: "127.0.0.1",
	idleTimeout: 0,
	async fetch(req) {
		if (!new URL(req.url).pathname.endsWith("/chat/completions"))
			return Response.json({ data: [{ id: "mock-1", object: "model" }] });
		const msgs: { role: string; content: unknown }[] = (await req.json()).messages ?? [];
		const last = msgs[msgs.length - 1];
		if (last?.role === "tool") return sse({ content: "tool-done" }, "stop");
		const said = text(last?.content);
		if (/TRIGGER_REPORT|previous turn was interrupted/.test(said)) {
			const args = JSON.stringify({ command: "coop report done reported" });
			const call = { index: 0, id: `call_${Date.now()}`, type: "function", function: { name: "bash", arguments: args } };
			return sse({ tool_calls: [call] }, "tool_calls");
		}
		const slow = /TRIGGER_SLOW(\d+)/.exec(said);
		if (slow) await Bun.sleep(Number(slow[1]) * 1000);
		return sse({ content: `ok:${said.slice(0, 30)}` }, "stop");
	},
});

type Run = { code: number; out: string; err: string };
type Event = { kind: string; task?: string; status?: string; was?: string; report?: string };

const failures: string[] = [];
const check = (host: string, what: string, ok: boolean, detail: unknown = "") => {
	console.log(`${ok ? "ok  " : "FAIL"} ${host}: ${what}${ok ? "" : ` -- ${JSON.stringify(detail)}`}`);
	if (!ok) failures.push(`${host}: ${what}`);
};
const until = async <T>(get: () => T | undefined | false, ms: number): Promise<T | undefined> => {
	for (const end = Date.now() + ms; Date.now() < end; await Bun.sleep(200)) {
		const v = get();
		if (v) return v;
	}
	return undefined;
};
const alive = (pid: number) => {
	try {
		process.kill(pid, 0);
		return true;
	} catch {
		return false;
	}
};

async function host(agent: "omp" | "pi") {
	const real = Bun.which(agent);
	if (!real) throw new Error(`${agent} not on PATH`);
	const root = join(tmpdir(), `coop-e2e-${agent}-${process.pid}`);
	rmSync(root, { recursive: true, force: true });
	const bin = join(root, "bin");
	const repo = join(root, "alpha");
	const state = join(root, "state/coopdinator");
	mkdirSync(bin, { recursive: true });
	mkdirSync(join(repo, ".agent/tasks/todo"), { recursive: true });
	mkdirSync(join(state, "delegates"), { recursive: true });
	mkdirSync(join(root, "pi-agent"), { recursive: true });
	writeFileSync(join(root, "pi-agent/auth.json"), "{}");
	writeFileSync(join(state, "repos.json"), `${JSON.stringify([repo])}\n`);
	// The host as coop runs it, pointed at the fake model. A TUI (`coop attach`) becomes one
	// non-interactive turn on the resumed session, standing in for the user typing and quitting.
	const offline = agent === "omp" ? "--offline" : "";
	writeFileSync(
		join(bin, agent),
		`#!/bin/sh
[ "$1" = session ] && exec "${real}" "$@"
set -- --no-extensions -e "${MOCK}" --model mock/mock-1 ${offline} "$@"
case " $* " in *" --mode rpc "*) exec "${real}" "$@" ;; esac
exec "${real}" "$@" -p "TRIGGER_PLAIN attached"
`,
		{ mode: 0o755 },
	);
	const env: Record<string, string | undefined> = {
		...process.env,
		PATH: `${bin}:${COOP_DIR}:${process.env.PATH}`,
		XDG_STATE_HOME: join(root, "state"),
		PI_CODING_AGENT_DIR: join(root, "pi-agent"),
		COOP_MOCK_PORT: String(server.port),
		COOP_TURN_SECONDS: String(TURN_SECONDS),
		GIT_CONFIG_GLOBAL: "/dev/null",
		GIT_CONFIG_NOSYSTEM: "1",
		GIT_AUTHOR_NAME: "t",
		GIT_AUTHOR_EMAIL: "t@t",
		GIT_COMMITTER_NAME: "t",
		GIT_COMMITTER_EMAIL: "t@t",
	};
	for (const k of ["COOP_DELEGATE", "COOP_REPO", "COOP_SLUG", "COOP_EXTENSION"]) delete env[k];

	const run = async (cmd: string[]): Promise<Run> => {
		const p = Bun.spawn(cmd, { cwd: root, env, stdout: "pipe", stderr: "pipe", stdin: "ignore" });
		const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
		return { code, out, err };
	};
	const coop = (...args: string[]) => run([join(COOP_DIR, "coop"), ...args]);
	const del = (slug: string): { state: string; session_id?: string; pid?: number; report?: string } | undefined => {
		const f = join(state, `delegates/alpha__${slug}.json`);
		return existsSync(f) ? JSON.parse(readFileSync(f, "utf8")) : undefined;
	};
	const task = (slug: string, brief: string) =>
		writeFileSync(
			join(repo, `.agent/tasks/todo/${slug}.md`),
			`---\nagent: ${agent}\n---\n# ${slug}\n\n## Brief\n${brief}\n`,
		);
	const startDaemon = () =>
		Bun.spawn([join(COOP_DIR, "coop"), "daemon"], {
			cwd: root,
			env,
			stdout: "ignore",
			stderr: Bun.file(join(root, "daemon.log")),
		});
	const sessionText = (slug: string) => {
		const dir = join(state, "sessions", `alpha__${slug}`);
		const walk = (d: string): string =>
			readdirSync(d, { withFileTypes: true })
				.map(e => (e.isDirectory() ? walk(join(d, e.name)) : readFileSync(join(d, e.name), "utf8")))
				.join("\n");
		return existsSync(dir) ? walk(dir) : "";
	};

	await run(["git", "init", "-q", "-b", "main", repo]);
	await run(["git", "-C", repo, "commit", "-q", "--allow-empty", "-m", "init"]);
	for (const [slug, brief] of [
		["done", "TRIGGER_REPORT"],
		["steer", "TRIGGER_SLOW4"],
		["noreport", "plain"],
		["timeout", "TRIGGER_SLOW60"],
		["attach", "TRIGGER_SLOW60"],
		["readopt", "TRIGGER_SLOW60"],
	])
		task(slug, brief);

	let daemon = startDaemon();
	await until(() => existsSync(join(state, "daemon.sock")), 5000);
	const events: Event[] = [];
	const watcher = Bun.spawn([join(COOP_DIR, "coop"), "watch", "--follow"], { cwd: root, env, stdout: "pipe" });
	(async () => {
		let buf = "";
		for await (const chunk of watcher.stdout.pipeThrough(new TextDecoderStream())) {
			buf += chunk;
			for (let i = buf.indexOf("\n"); i >= 0; i = buf.indexOf("\n")) {
				events.push(JSON.parse(buf.slice(0, i)));
				buf = buf.slice(i + 1);
			}
		}
	})();
	const event = (slug: string, status: string, ms = 60000, after = 0) =>
		until(() => events.slice(after).find(e => e.kind === "delegate" && e.task === `alpha/${slug}` && e.status === status), ms);

	const scenarios = {
		async done() {
			const r = await coop("start", "alpha", "done");
			check(agent, "start reports the delegate", r.code === 0 && r.out.startsWith("alpha/done: delegate") && r.out.includes(`(${agent})`), r);
			const e = await event("done", "done");
			check(agent, "report done arrives as a done event via watch --follow", e?.report === "reported", e);
			const pid = del("done")?.pid ?? 0;
			const end = await coop("end", "alpha", "done");
			check(agent, "end stops the child and drops the delegate file", end.code === 0 && !alive(pid) && !del("done"), {
				end,
				pid,
			});
		},
		async steer() {
			await coop("start", "alpha", "steer");
			const s = await coop("send", "alpha", "steer", "TRIGGER_REPORT");
			check(agent, "send while busy steers", s.out.includes("steered into its turn"), s);
			const e = await event("steer", "done", 30000);
			check(agent, "the steered message ends the same turn with a report", !!e, events);
		},
		async noreport() {
			await coop("start", "alpha", "noreport");
			const e = await event("noreport", "error");
			check(agent, "a turn without coop report is an error", !!e?.report?.includes("without coop report"), e);
			const n = events.length;
			const s = await coop("send", "alpha", "noreport", "TRIGGER_REPORT");
			check(agent, "send while idle starts a turn", s.out.includes("new turn started"), s);
			check(agent, "that turn reports done", !!(await event("noreport", "done", 30000, n)), events);
		},
		async timeout() {
			await coop("start", "alpha", "timeout");
			const e = await event("timeout", "error", (TURN_SECONDS + 40) * 1000);
			check(agent, "the turn limit aborts the turn into an error", !!e?.report?.includes("limit"), e);
		},
		async attach() {
			await coop("start", "alpha", "attach");
			await until(() => del("attach")?.session_id, 10000);
			const before = del("attach")?.pid ?? 0;
			const a = await coop("attach", "alpha", "attach");
			check(agent, "attach on a busy delegate runs the TUI and hands it back", a.code === 0 && a.out.includes("back with the daemon"), a);
			const text = sessionText("attach");
			check(agent, "the busy turn was aborted", text.includes('"stopReason":"aborted"'));
			check(agent, "the attached session took the user's turn", text.includes("TRIGGER_PLAIN attached"));
			const d = del("attach");
			check(agent, "back with the daemon: a new RPC child, idle", d?.state === "idle" && !!d.pid && d.pid !== before && alive(d.pid) && !alive(before), d);
		},
	};
	await Promise.all(Object.values(scenarios).map(s => s()));

	await coop("start", "alpha", "readopt");
	const busy = await until(() => del("readopt")?.state === "working" && del("readopt"), 10000);
	daemon.kill("SIGTERM");
	const code = await daemon.exited;
	const after = del("readopt");
	check(agent, "daemon exits 0 on SIGTERM and its children with it", code === 0 && !!busy?.pid && !alive(busy.pid), { code, busy });
	check(agent, "the working delegate keeps its file and session id", after?.state === "working" && !!after.session_id && after.session_id === busy?.session_id, after);
	const n = events.length;
	daemon = startDaemon();
	const e = await event("readopt", "done", 40000, n);
	const back = del("readopt");
	check(agent, "a restarted daemon re-adopts it and continues the interrupted turn", e?.report === "reported", e);
	check(agent, "on the same session", back?.session_id === busy?.session_id, { back, busy });
	const dup = await coop("watch", "--follow");
	check(agent, "a second follower is refused", dup.code === 1 && dup.err === "watch already running\n", dup);

	watcher.kill();
	daemon.kill("SIGTERM");
	await daemon.exited;
	if (!failures.length) rmSync(root, { recursive: true, force: true });
	else console.log(`kept ${root} (daemon.log, state/coopdinator/logs)`);
}

const hosts = process.argv.slice(2) as ("omp" | "pi")[];
for (const h of hosts.length ? hosts : (["omp", "pi"] as const)) await host(h);
server.stop(true);
console.log(failures.length ? `${failures.length} failed` : "all passed");
process.exit(failures.length ? 1 : 0);
