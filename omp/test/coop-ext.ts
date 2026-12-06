// End-to-end test of omp/extensions/coop.ts in omp and upstream pi, over RPC mode.
// A fake `coop` on PATH stands in for `coop watch --follow`; a local fake model answers every turn (no API spend).
// Run: bun omp/test/coop-ext.ts
// Env: HOSTS=omp,pi (default both); PI_CLI=<path to pi's dist/bundle/cli.js> (default /tmp/pi-compat install);
//      KEEP=1 keeps the temp dir with logs.
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, appendFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { FileSink, Subprocess } from "bun";

const EXT = new URL("../extensions/coop.ts", import.meta.url).pathname;
const PROVIDER = new URL("./mock-provider.ts", import.meta.url).pathname;
const PI_CLI = process.env.PI_CLI ?? "/tmp/pi-compat/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js";
const HOSTS = (process.env.HOSTS ?? "omp,pi").split(",") as ("omp" | "pi")[];
const COORD_MARK = "You are Simão's coordinator for a fleet of coding delegates.";
const DELEGATE_MARK = "You work one task from the coop queue.";

// Fake model: records each chat request's system text, last user text and timing.
// A last user text with "slowN" holds the reply N seconds, so a turn is still running.
type Req = { system: string; user: string; start: number; done: number };
const reqs: Req[] = [];
const text = (c: unknown): string =>
	typeof c === "string" ? c : Array.isArray(c) ? c.map((p: { text?: string }) => p.text ?? "").join("\n") : "";
const server = Bun.serve({
	port: 0,
	hostname: "127.0.0.1",
	async fetch(req) {
		if (!new URL(req.url).pathname.endsWith("/chat/completions")) return Response.json({ data: [{ id: "mock-1", object: "model" }] });
		const msgs: { role: string; content: unknown }[] = (await req.json()).messages ?? [];
		const users = msgs.filter(m => m.role === "user");
		const r: Req = {
			system: msgs.filter(m => m.role === "system" || m.role === "developer").map(m => text(m.content)).join("\n"),
			user: text(users[users.length - 1]?.content),
			start: Date.now(),
			done: 0,
		};
		reqs.push(r);
		const slow = msgs[msgs.length - 1]?.role === "user" ? /slow(\d+)/.exec(r.user) : null;
		if (slow) await Bun.sleep(Number(slow[1]) * 1000);
		r.done = Date.now();
		const chunk = (delta: object, finish: string | null) =>
			`data: ${JSON.stringify({ id: "c1", object: "chat.completion.chunk", created: 0, model: "mock-1", choices: [{ index: 0, delta, finish_reason: finish }] })}\n\n`;
		const usage = { id: "c1", object: "chat.completion.chunk", created: 0, model: "mock-1", choices: [], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } };
		return new Response(`${chunk({ role: "assistant", content: "ok" }, null)}${chunk({}, "stop")}data: ${JSON.stringify(usage)}\n\ndata: [DONE]\n\n`, {
			headers: { "content-type": "text/event-stream" },
		});
	},
});

const FAKE_COOP = `#!/usr/bin/env bash
# Fake coop: only 'watch --follow --owner <id>'. Like the real one: refuses an owner another follower holds, and prints
# {"kind":"main"} when it gets the main lock. Relays lines the test appends to $COOP_STATE_DIR/feed.
[ "\${1:-} \${2:-} \${3:-}" = "watch --follow --owner" ] && [ -n "\${4:-}" ] || { echo "fake coop: unsupported: $*" >&2; exit 2; }
exec 8>"$COOP_STATE_DIR/owner.lock"
flock -n 8 || { echo "watch already running" >&2; exit 1; }
echo "$4" > "$COOP_STATE_DIR/watch.owner"
echo $$ > "$COOP_STATE_DIR/watch.pid"
exec 9>"$COOP_STATE_DIR/watch.lock"
flock -n 9 && echo '{"kind": "main"}'
exec tail -n 0 -F "$COOP_STATE_DIR/feed"
`;

// A TZ whose local hour is about 12 now, so the 09:00 daily check fires whatever the real time is.
const off = 12 - new Date().getUTCHours();
const TZ = off >= 0 ? `Etc/GMT-${off}` : `Etc/GMT+${-off}`;

const sleep = Bun.sleep;
const alive = (pid: number) => {
	try {
		process.kill(pid, 0);
		return true;
	} catch {
		return false;
	}
};
async function until<T>(what: string, f: () => T | undefined | false, ms = 20000): Promise<T> {
	const end = Date.now() + ms;
	for (;;) {
		const v = f();
		if (v) return v;
		if (Date.now() > end) throw new Error(`timeout: ${what}`);
		await sleep(50);
	}
}
let failures = 0;
const check = (host: string, name: string, ok: boolean, detail = "") => {
	console.log(`${ok ? "ok  " : "FAIL"} [${host}] ${name}${ok || !detail ? "" : `: ${detail}`}`);
	if (!ok) failures++;
};

type Frame = { type?: string; id?: string; method?: string; message?: unknown; [k: string]: unknown };
class Agent {
	frames: Frame[] = [];
	busy = false;
	proc: Subprocess;
	stdin: FileSink;
	n = 0;
	constructor(
		readonly host: "omp" | "pi",
		dir: string,
		env: Record<string, string | undefined>,
	) {
		const common = ["--mode", "rpc", "--no-extensions", "-e", PROVIDER, "-e", EXT, "--model", "mock/mock-1", "--session-dir", join(dir, "sess")];
		const cmd = host === "omp" ? ["omp", ...common, "--offline", "--approval-mode", "yolo"] : ["node", PI_CLI, ...common];
		const proc = Bun.spawn(cmd, { stdin: "pipe", stdout: "pipe", stderr: Bun.file(join(dir, `${host}.stderr`)), env, cwd: dir });
		this.proc = proc;
		this.stdin = proc.stdin;
		const log = join(dir, `${host}.rpc.jsonl`);
		(async () => {
			let buf = "";
			for await (const chunk of proc.stdout) {
				buf += new TextDecoder().decode(chunk);
				for (let i = buf.indexOf("\n"); i >= 0; i = buf.indexOf("\n")) {
					const line = buf.slice(0, i);
					buf = buf.slice(i + 1);
					appendFileSync(log, `${line}\n`);
					try {
						const f: Frame = JSON.parse(line);
						this.frames.push(f);
						if (f.type === "agent_start") this.busy = true;
						if (f.type === "session_settled" || f.type === "agent_settled") this.busy = false;
					} catch {}
				}
			}
		})();
	}
	async boot() {
		if (this.host === "omp") await until("ready", () => this.frames.some(f => f.type === "ready"), 30000);
		await this.request({ type: "get_state" });
	}
	async request(o: { type: string; [k: string]: unknown }) {
		const id = `r${++this.n}`;
		this.stdin.write(`${JSON.stringify({ id, ...o })}\n`);
		this.stdin.flush();
		return until(`response ${o.type}`, () => this.frames.find(f => f.type === "response" && f.id === id), 30000);
	}
	async idle() {
		await sleep(300);
		await until("idle", () => !this.busy, 30000);
	}
	async prompt(message: string) {
		await this.idle();
		const mark = this.frames.length;
		await this.request({ type: "prompt", message });
		await sleep(200);
		return mark;
	}
	notices = (since = 0) =>
		this.frames
			.slice(since)
			.filter(f => f.type === "extension_ui_request" && f.method === "notify")
			.map(f => String(f.message));
	async stop() {
		if (this.proc.exitCode !== null) return;
		this.stdin.end();
		await Promise.race([this.proc.exited, sleep(10000)]);
		this.proc.kill("SIGKILL");
	}
}

const reqAfter = (from: number, pred: (r: Req) => boolean) => reqs.slice(from).find(pred);

async function coordinator(host: "omp" | "pi", root: string) {
	const dir = join(root, `${host}-coord`);
	const state = join(dir, "state");
	const bin = join(dir, "bin");
	mkdirSync(state, { recursive: true });
	mkdirSync(bin);
	writeFileSync(join(bin, "coop"), FAKE_COOP);
	chmodSync(join(bin, "coop"), 0o755);
	const feed = join(state, "feed");
	writeFileSync(feed, "");
	const pidFile = join(state, "watch.pid");
	const readPid = () => (existsSync(pidFile) ? Number(readFileSync(pidFile, "utf8")) : 0);
	const dailyLines = () =>
		(existsSync(join(state, "events.jsonl")) ? readFileSync(join(state, "events.jsonl"), "utf8") : "")
			.split("\n")
			.filter(l => l.includes('"kind":"daily"')).length;

	const env = { ...process.env, PATH: `${bin}:${process.env.PATH}`, COOP_STATE_DIR: state, COOP_TEST_MOCK_URL: server.url.href + "v1", TZ, PI_CODING_AGENT_DIR: join(dir, "pi-agent") };
	delete env.COOP_DELEGATE;
	const a = new Agent(host, dir, env);
	try {
		await a.boot();

		// /coop on spawns the watcher; the daily note is written once and asked for.
		let r0 = reqs.length;
		await a.prompt("/coop on");
		const pid1 = await until("watcher pid", () => readPid());
		check(host, "/coop on spawns watcher", alive(pid1));
		const daily = await until("daily turn", () => reqAfter(r0, r => r.user.includes("daily:")));
		check(host, "daily line written", dailyLines() === 1, `${dailyLines()} lines`);
		check(host, "daily turn carries coordinator skill", daily.system.includes(COORD_MARK));

		// A watcher event becomes a follow-up turn with the coordinator skill in its system prompt; fleet rides along.
		await a.idle();
		await sleep(300);
		r0 = reqs.length;
		appendFileSync(feed, `${JSON.stringify({ at: "x", kind: "delegate", task: "repo/fake-slug", status: "done", was: "working", report: "### Summary\nall good" })}\n`);
		appendFileSync(feed, `${JSON.stringify({ kind: "fleet", doing: 2, cap: 10, todo: 3 })}\n`);
		const ev = await until("event turn", () => reqAfter(r0, r => r.user.includes("repo/fake-slug")));
		check(host, "event becomes a turn with coordinator skill", ev.system.includes(COORD_MARK));
		check(host, "fleet rides in the same batch", ev.user.includes("fleet: doing 2/10, todo 3"), ev.user);

		// A lone fleet line does not start a turn.
		await a.idle();
		r0 = reqs.length;
		appendFileSync(feed, `${JSON.stringify({ kind: "fleet", doing: 1, cap: 10, todo: 0 })}\n`);
		await sleep(2500);
		check(host, "lone fleet line sends nothing", reqs.length === r0);

		// An event arriving mid-reply waits for the running turn, then gets its own follow-up turn.
		let m = a.frames.length;
		r0 = reqs.length;
		await a.prompt("slow4 busy-turn");
		const busy = await until("slow turn reaches model", () => reqAfter(r0, r => r.user.includes("slow4 busy-turn")));
		const sentMidReply = busy.done === 0;
		appendFileSync(feed, `${JSON.stringify({ kind: "delegate", task: "repo/mid-reply", status: "blocked", was: "working" })}\n`);
		const mid = await until("mid-reply event turn", () => reqAfter(r0, r => r.user.includes("repo/mid-reply")), 30000);
		const errors = a.frames.slice(m).filter(f => String(f.type).includes("error") || (f.type === "response" && f.success === false));
		check(host, "mid-reply event waits for the running turn", sentMidReply && mid.start >= busy.done, `sent mid-reply ${sentMidReply}, event at ${mid.start}, busy done ${busy.done}`);
		check(host, "mid-reply event reaches model with coordinator skill", mid.system.includes(COORD_MARK));
		check(host, "mid-reply event: no error", !errors.length && !a.notices(m).some(n => n.includes("not delivered")), JSON.stringify(errors).slice(0, 300));

		// Watcher dying unexpectedly is restarted.
		m = a.frames.length;
		process.kill(pid1, "SIGKILL");
		const pid2 = await until("restarted watcher", () => readPid() !== pid1 && readPid());
		check(host, "dead watcher restarts", alive(pid2) && a.notices(m).some(n => n.includes("restarting")));

		// /coop off kills the watcher and stops injecting.
		await a.prompt("/coop off");
		await until("watcher gone", () => !alive(pid2), 5000).catch(() => false);
		check(host, "/coop off kills watcher", !alive(pid2));
		r0 = reqs.length;
		await a.prompt("plain-after-off");
		const plain = await until("plain turn", () => reqAfter(r0, r => r.user.includes("plain-after-off")));
		check(host, "off injects nothing", !plain.system.includes(COORD_MARK));

		check(host, "watcher owner is the session id", /^[A-Za-z0-9._-]+$/.test(readFileSync(join(state, "watch.owner"), "utf8").trim()));

		// Another session holds the main lock: on, but not main, so no daily note.
		// One process holds a lock so killing it frees the lock (flock -c leaves a child holding it).
		const hold = (file: string) => {
			const p = Bun.spawn(["bash", "-c", 'exec 9>"$0"; flock 9; echo held; exec sleep 60', join(state, file)], { stdout: "pipe" });
			return new Response(p.stdout).body!.getReader().read().then(() => p);
		};
		const status = async () => {
			const m = a.frames.length;
			await a.prompt("/coop");
			await until("status", () => a.notices(m).length > 0, 5000).catch(() => false);
			return a.notices(m).join(" | ");
		};
		const mainHolder = await hold("watch.lock");
		await a.prompt("/coop on");
		const pidNotMain = await until("watcher pid", () => readPid() !== pid2 && readPid());
		await sleep(1000);
		const notMain = await status();
		check(host, "main lock held: on, not main", notMain.startsWith("coop is on (not main"), notMain);
		await a.prompt("/coop off");
		mainHolder.kill("SIGKILL");
		await mainHolder.exited;

		// This session's owner already followed elsewhere: stays off.
		const ownerHolder = await hold("owner.lock");
		m = a.frames.length;
		await a.prompt("/coop on");
		const sameSession = "coop is already on for this session in another process";
		await until("owner notice", () => a.notices(m).some(n => n.includes(sameSession)), 5000).catch(() => false);
		check(host, "owner held: notifies", a.notices(m).some(n => n.includes(sameSession)), a.notices(m).join(" | "));
		const off = await status();
		check(host, "owner held: stays off", off.startsWith("coop is off"), off);
		ownerHolder.kill("SIGKILL");
		await ownerHolder.exited;

		// Back on: the daily line is not written twice in one day.
		await a.prompt("/coop on");
		const pid3 = await until("watcher pid again", () => readPid() !== pidNotMain && readPid());
		await sleep(3000);
		check(host, "daily line written once per day", dailyLines() === 1, `${dailyLines()} lines`);

		// session_shutdown kills the watcher.
		await a.idle();
		await a.stop();
		await until("watcher gone at shutdown", () => !alive(pid3), 5000).catch(() => false);
		check(host, "session_shutdown kills watcher", !alive(pid3));
	} finally {
		await a.stop();
	}
}

async function delegate(host: "omp" | "pi", root: string) {
	const dir = join(root, `${host}-delegate`);
	const state = join(dir, "state");
	mkdirSync(state, { recursive: true });
	const env = { ...process.env, COOP_DELEGATE: "1", COOP_STATE_DIR: state, COOP_TEST_MOCK_URL: server.url.href + "v1", TZ, PI_CODING_AGENT_DIR: join(dir, "pi-agent") };
	const a = new Agent(host, dir, env);
	try {
		await a.boot();
		const r0 = reqs.length;
		// No /coop command: the text reaches the model as a plain prompt.
		await a.prompt("/coop on");
		const r = await until("delegate turn", () => reqAfter(r0, x => x.user.includes("/coop on")));
		check(host, "delegate: no /coop command", !existsSync(join(state, "watch.pid")));
		check(host, "delegate: injects delegate skill", r.system.includes(DELEGATE_MARK) && !r.system.includes(COORD_MARK));
	} finally {
		await a.stop();
	}
}

const root = mkdtempSync(join(tmpdir(), "coop-ext-"));
try {
	for (const host of HOSTS) {
		if (host === "pi" && !existsSync(PI_CLI)) {
			check(host, "pi cli present", false, `${PI_CLI} missing; set PI_CLI`);
			continue;
		}
		await coordinator(host, root).catch(e => check(host, "coordinator run", false, String(e)));
		await delegate(host, root).catch(e => check(host, "delegate run", false, String(e)));
	}
} finally {
	server.stop(true);
	if (process.env.KEEP || failures) console.log(`logs: ${root}`);
	else rmSync(root, { recursive: true, force: true });
}
console.log(failures ? `${failures} failed` : "all passed");
process.exit(failures ? 1 : 0);
