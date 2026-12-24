import { cueText } from '#lib/cues/templates.js';
import { say } from '#lib/cues/speaker.svelte.js';
import type { CookRecipe, CookTimer } from '#lib/server/contracts/recipes.js';

export type StepTimer = CookRecipe['steps'][number]['timers'][number];

/** "30 sec", "4 min", "1 min 30 sec", "1 h 20 min". */
export function duration(seconds: number) {
	const parts = [
		[Math.floor(seconds / 3600), 'h'],
		[Math.floor((seconds % 3600) / 60), 'min'],
		[seconds % 60, 'sec']
	] as const;
	return parts
		.filter(([n]) => n)
		.map(([n, unit]) => `${n} ${unit}`)
		.join(' ');
}

/** What the step says: "4 min", or "8–10 min" for a range. */
export function stated({ seconds, maxSeconds }: StepTimer) {
	if (maxSeconds === null) return duration(seconds);
	const [low, high] = [duration(seconds), duration(maxSeconds)];
	const unit = / \D+$/;
	return low.match(unit)?.[0] === high.match(unit)?.[0] && !/\d.*\d /.test(low.replace(/^\d+/, ''))
		? `${low.replace(unit, '')}–${high}`
		: `${low} to ${high}`;
}

/** `0:09`, `24:59`, `1:20:00`. */
export function clock(seconds: number) {
	const [h, m, s] = [Math.floor(seconds / 3600), Math.floor((seconds % 3600) / 60), seconds % 60];
	const two = (n: number) => String(n).padStart(2, '0');
	return h ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}

type Running = { id: string; name: string; ends: number };
/** A timer started, given more time or stopped, for the cook that is saved. */
export type TimerChange = { start: CookTimer } | { stop: string };

/** One that ended longer ago than this, with the page closed, doesn't ring any more. */
const tooLate = 3_600_000;
/** How often a ringing timer's name is said again, with spoken cues on. */
const sayAgain = 20_000;

/** The timers running in cook mode. Each keeps its name, so several can run at once. */
export class CookTimers {
	#changed: (change: TimerChange) => void;
	#now = $state(Date.now());
	#running = $state<Running[]>([]);

	/** Soonest first, with the seconds left, or the seconds since it was up. */
	readonly all = $derived(
		this.#running
			.map((t) => ({
				...t,
				left: Math.max(0, Math.ceil((t.ends - this.#now) / 1000)),
				over: Math.max(0, Math.floor((this.#now - t.ends) / 1000))
			}))
			.sort((a, b) => a.ends - b.ends)
	);
	/** The ones that are up and not stopped yet. */
	readonly up = $derived(this.all.filter((t) => !t.left));
	/** When to ring, or since when. Null with nothing to ring for. */
	readonly ringsAt = $derived(this.all.find((t) => this.#now - t.ends < tooLate)?.ends ?? null);
	readonly ringing = $derived(this.ringsAt !== null && this.ringsAt <= this.#now);

	constructor(saved: readonly CookTimer[] = [], changed: (change: TimerChange) => void = () => {}) {
		this.#changed = changed;
		this.show(saved);
	}

	/** The timers as they were saved: after a reload, or from another device. */
	show(saved: readonly CookTimer[]) {
		this.#now = Date.now();
		this.#running = saved.flatMap(({ id, label, endsAt }) =>
			endsAt ? [{ id, name: label, ends: Date.parse(endsAt) }] : []
		);
	}

	/** A change another tab made and saved. */
	heard(change: TimerChange) {
		const id = 'start' in change ? change.start.id : change.stop;
		this.#now = Date.now();
		this.#running = this.#running.filter((t) => t.id !== id);
		if ('start' in change && change.start.endsAt) {
			const { label, endsAt } = change.start;
			this.#running.push({ id, name: label, ends: Date.parse(endsAt) });
		}
	}

	#run(id: string, name: string, seconds: number, ends: number) {
		const endsAt = new Date(ends).toISOString();
		const change = { start: { id, label: name, seconds, endsAt, leftSeconds: null } };
		this.heard(change);
		this.#changed(change);
	}

	start(name: string, seconds: number) {
		this.#run(crypto.randomUUID(), name, seconds, Date.now() + seconds * 1000);
		say('cookTimerStart', cueText('cookTimerStart', { name, time: duration(seconds) }));
	}

	/** More time for one that is up. */
	extend(id: string, seconds: number) {
		const timer = this.#running.find((t) => t.id === id);
		if (timer) this.#run(id, timer.name, seconds, Date.now() + seconds * 1000);
	}

	/** Stops one. The returned function takes that back. */
	stop(id: string) {
		const timer = this.#running.find((t) => t.id === id);
		const change = { stop: id };
		this.heard(change);
		this.#changed(change);
		return () => {
			if (!timer) return;
			const seconds = Math.max(1, Math.round((timer.ends - Date.now()) / 1000));
			this.#run(id, timer.name, seconds, timer.ends);
		};
	}

	/** Runs the clock. Call from an effect: it does nothing while no timer runs. */
	tick() {
		if (!this.#running.length) return;
		let said = new Map<string, number>();
		const beat = setInterval(() => {
			this.#now = Date.now();
			for (const t of this.#running) {
				const over = this.#now - t.ends;
				const round = Math.floor(over / sayAgain);
				if (over < 0 || over > tooLate || said.get(t.id) === round) continue;
				// Later rounds come on time; a first one long past is only shown and rung.
				said = new Map(said).set(t.id, round);
				say('cookTimerDone', cueText('cookTimerDone', { name: t.name }), t.ends + round * sayAgain);
			}
		}, 250);
		return () => clearInterval(beat);
	}
}
