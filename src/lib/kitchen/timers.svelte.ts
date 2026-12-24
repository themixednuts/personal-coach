import { cueText } from '#lib/cues/templates.js';
import { say } from '#lib/cues/speaker.svelte.js';
import type { CookRecipe } from '#lib/server/contracts/recipes.js';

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

type Running = { id: number; name: string; ends: number };

/** The timers running in cook mode. Each keeps its name, so several can run at once. */
export class CookTimers {
	#next = 1;
	#now = $state(Date.now());
	#running = $state<Running[]>([]);

	/** Soonest first, with the seconds left. */
	readonly all = $derived(
		this.#running
			.map((t) => ({ ...t, left: Math.max(0, Math.ceil((t.ends - this.#now) / 1000)) }))
			.sort((a, b) => a.ends - b.ends)
	);

	start(name: string, seconds: number) {
		this.#now = Date.now();
		this.#running.push({ id: this.#next++, name, ends: this.#now + seconds * 1000 });
		say('cookTimerStart', cueText('cookTimerStart', { name, time: duration(seconds) }));
	}

	stop(id: number) {
		this.#running = this.#running.filter((t) => t.id !== id);
	}

	/** Runs the clock. Call from an effect: it does nothing while no timer runs. */
	tick() {
		if (!this.#running.length) return;
		const beat = setInterval(() => {
			const before = this.#now;
			this.#now = Date.now();
			for (const t of this.#running)
				if (t.ends > before && t.ends <= this.#now)
					say('cookTimerDone', cueText('cookTimerDone', { name: t.name }), t.ends);
		}, 250);
		return () => clearInterval(beat);
	}
}
