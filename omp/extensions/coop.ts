// coop: the coopdinator in an omp or pi session.
// Coordinator (COOP_DELEGATE unset): /coop on|off runs `coop watch --follow --owner <session id>`, turns its
// event lines into follow-up turns, injects the coopdinator skill and, in the main session, asks for the
// 09:00 daily note.
// Delegate (COOP_DELEGATE=1): injects the coop-delegate skill, nothing else.
// Loads in omp (Bun) and upstream pi (Node): node: builtins only, host types declared structurally.
import { type ChildProcess, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { appendFileSync, mkdirSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

interface Ctx {
	ui: { notify(msg: string, type?: "info" | "warning" | "error"): void };
	sessionManager?: { getSessionId?(): string | undefined };
}
interface Api {
	on(event: "before_agent_start", handler: (event: { systemPrompt?: string | string[] }) => unknown): void;
	on(event: "session_shutdown", handler: () => unknown): void;
	registerCommand(name: string, opts: { description: string; handler: (args: string, ctx: Ctx) => Promise<void> }): void;
	sendUserMessage(content: string, opts?: { deliverAs: "followUp" }): unknown;
}

const BATCH_MS = 1000;
const DAILY_MS = 60_000;
const DAILY_FIRST_MS = 2000; // first check once the watcher had time to say it is main
const DAILY_HOUR = 9;
const RESTART_WINDOW_MS = 5 * 60_000;
const RESTART_MAX = 3;

const skill = (name: string): string =>
	readFileSync(new URL(`../skills/${name}/SKILL.md`, import.meta.url), "utf8")
		.replace(/^---\n[\s\S]*?\n---\n/, "")
		.trim();

// omp hands before_agent_start a string[] system prompt, pi a string; answer in the shape received.
const appendPrompt = (sp: string | string[] | undefined, add: string): string | string[] =>
	Array.isArray(sp) ? [...sp, add] : `${sp ?? ""}\n\n${add}`;

type Event = { kind?: string; task?: string; status?: string; was?: string; report?: string; file?: string; text?: string; doing?: number; cap?: number; todo?: number };

const render = (line: string): string => {
	let e: Event;
	try {
		e = JSON.parse(line);
	} catch {
		return `- ${line}`;
	}
	switch (e.kind) {
		case "delegate":
			return `- ${e.task}: ${e.status}${e.was ? ` (was ${e.was})` : ""}${e.report ? `\n  report:\n${e.report.replace(/^/gm, "    ")}` : ""}`;
		case "delegate-gone":
			return `- ${e.task}: delegate gone`;
		case "todo":
			return `- new todo: ${e.file}`;
		case "note":
			return `- note: ${e.text}`;
		case "fleet":
			return `fleet: doing ${e.doing}/${e.cap}, todo ${e.todo}`;
		default:
			return `- ${line}`;
	}
};

const localDate = (d: Date): string =>
	`${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

export default function coop(pi: Api) {
	if (process.env.COOP_DELEGATE === "1") {
		const text = skill("coop-delegate");
		pi.on("before_agent_start", e => ({ systemPrompt: appendPrompt(e.systemPrompt, text) }));
		return;
	}

	const coordinator = skill("coopdinator");
	const stateDir = process.env.COOP_STATE_DIR || join(homedir(), ".local/state/coopdinator");
	const eventsFile = join(stateDir, "events.jsonl");

	let on = false;
	// This session's id names its watcher (`coop watch --owner`); delegates it starts, resumes or
	// messages report to it. The main watcher also gets todo, notes and orphaned delegates.
	let owner = "";
	let isMain = false;
	let ctx: Ctx | undefined;
	let watcher: ChildProcess | undefined;
	let pending: string[] = [];
	let fleet: string | undefined;
	let flushTimer: ReturnType<typeof setTimeout> | undefined;
	let restartTimer: ReturnType<typeof setTimeout> | undefined;
	let dailyFirst: ReturnType<typeof setTimeout> | undefined;
	let dailyTimer: ReturnType<typeof setInterval> | undefined;
	let restarts: number[] = [];
	let dailyDone: string | undefined;

	const notify = (msg: string, type: "info" | "warning" | "error" = "info") => ctx?.ui.notify(msg, type);

	// One call per host that never loses the message, whatever state the session is in when it lands:
	// - pi: deliverAs followUp starts a turn when idle and queues behind the run when streaming;
	//   a bare call while streaming is refused ("Agent is already processing").
	// - omp: a bare call starts a turn when idle and steers into the run when streaming (omp covers the
	//   idle/streaming race itself); an explicit followUp while idle is queued but starts no turn.
	// sendMessage(triggerTurn) would fit both, but omp skips before_agent_start for those turns, so
	// the coordinator skill would be missing. Only omp's API carries `logger`.
	// pi swallows send errors (its runtime reports them itself); omp may return a rejected promise.
	const deliver = async (text: string) => {
		try {
			await ("logger" in pi ? pi.sendUserMessage(text) : pi.sendUserMessage(text, { deliverAs: "followUp" }));
		} catch (err) {
			notify(`coop: event not delivered: ${err instanceof Error ? err.message : err}\n${text}`, "error");
		}
	};

	const flush = () => {
		flushTimer = undefined;
		if (!pending.length) return; // a fleet line never travels alone; it waits for the next batch
		const lines = fleet ? [...pending, fleet] : pending;
		pending = [];
		fleet = undefined;
		deliver(`coop events:\n${lines.join("\n")}`);
	};

	const onLine = (line: string) => {
		if (!line.trim()) return;
		let kind: unknown;
		try {
			kind = JSON.parse(line).kind;
		} catch {}
		if (kind === "main") {
			isMain = true; // not an event: this watcher now also runs the main round
			return;
		}
		const text = render(line);
		if (text.startsWith("fleet:")) fleet = text;
		else pending.push(text);
		flushTimer ??= setTimeout(flush, BATCH_MS);
	};

	const dailyTick = () => {
		if (!isMain) return;
		const now = new Date();
		if (now.getHours() < DAILY_HOUR) return;
		const date = localDate(now);
		if (dailyDone === date) return;
		let log = "";
		try {
			log = readFileSync(eventsFile, "utf8");
		} catch {}
		const seen = log.split("\n").some(l => {
			try {
				const e = JSON.parse(l);
				return e.kind === "daily" && e.date === date;
			} catch {
				return false;
			}
		});
		dailyDone = date;
		if (seen) return;
		mkdirSync(stateDir, { recursive: true });
		appendFileSync(eventsFile, `${JSON.stringify({ at: now.toISOString(), kind: "daily", date })}\n`);
		deliver(`daily: ${date}. Run the daily note per the coopdinator skill: ## sweep, ## fleet, ## scan.`);
	};

	const stop = () => {
		on = false;
		isMain = false;
		const w = watcher;
		watcher = undefined;
		w?.kill("SIGTERM");
		clearTimeout(flushTimer);
		clearTimeout(restartTimer);
		clearTimeout(dailyFirst);
		clearInterval(dailyTimer);
		flushTimer = restartTimer = dailyFirst = dailyTimer = undefined;
		pending = [];
		fleet = undefined;
	};

	const startWatcher = () => {
		restartTimer = undefined;
		isMain = false;
		let stderr = "";
		const w = spawn("coop", ["watch", "--follow", "--owner", owner], { stdio: ["ignore", "pipe", "pipe"] });
		watcher = w;
		w.stderr?.on("data", d => {
			stderr += d;
		});
		createInterface({ input: w.stdout! }).on("line", onLine);
		let ended = false;
		const end = (why: string) => {
			if (ended || watcher !== w) return; // already handled, or stopped on purpose
			ended = true;
			watcher = undefined;
			if (stderr.includes("watch already running")) {
				stop();
				notify("coop is already on for this session in another process", "warning");
				return;
			}
			const now = Date.now();
			restarts = restarts.filter(t => now - t < RESTART_WINDOW_MS);
			if (restarts.length >= RESTART_MAX) {
				stop();
				notify(`coop watch died ${RESTART_MAX} times in 5 min (${why}); coop is off`, "error");
				return;
			}
			restarts.push(now);
			const delay = 1000 * 2 ** restarts.length;
			notify(`coop watch died (${why}); restarting in ${delay / 1000}s`, "warning");
			restartTimer = setTimeout(startWatcher, delay);
		};
		w.on("error", err => end(err.message));
		w.on("close", (code, signal) => end(`${signal ?? `exit ${code}`}${stderr.trim() ? `: ${stderr.trim().split("\n").pop()}` : ""}`));
	};

	const start = () => {
		on = true;
		restarts = [];
		startWatcher();
		dailyFirst = setTimeout(dailyTick, DAILY_FIRST_MS);
		dailyTimer = setInterval(dailyTick, DAILY_MS);
	};

	pi.registerCommand("coop", {
		description: "coopdinator: /coop on | off | (status)",
		handler: async (args, c) => {
			ctx = c;
			const arg = args.trim();
			if (arg === "on") {
				if (on) return c.ui.notify("coop is already on in this session", "info");
				const id = c.sessionManager?.getSessionId?.()?.replace(/[^A-Za-z0-9._-]/g, "_");
				owner = id || randomUUID();
				start();
				c.ui.notify("coop on: watching the fleet", "info");
			} else if (arg === "off") {
				if (!on) return c.ui.notify("coop is already off", "info");
				stop();
				c.ui.notify("coop off", "info");
			} else if (!arg) {
				const state = on
					? `on (${isMain ? "main" : "not main"}, watcher ${watcher?.pid ? `pid ${watcher.pid}` : "restarting"})`
					: "off";
				c.ui.notify(`coop is ${state} in this session; the state is not kept across sessions`, "info");
			} else {
				c.ui.notify("usage: /coop on | off", "warning");
			}
		},
	});

	pi.on("before_agent_start", e => (on ? { systemPrompt: appendPrompt(e.systemPrompt, coordinator) } : undefined));
	pi.on("session_shutdown", stop);
}
