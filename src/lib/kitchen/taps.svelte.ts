import { browser } from '$app/env';
import type { ActionResult } from '$app/forms';
import { postAction, problemText, unanswered } from '#lib/ui/action.js';
import { showToast } from '#lib/ui/toast.svelte.js';
import { refreshKitchen } from './changes.svelte.js';

/** What was last said of a line, until the server has it. */
type Tap = { ticked: boolean; location: string | null; at: number };

const kept = 'coach-shopping-taps';
const retryEvery = 8000;
const patience = 10_000;

/** A shop's connection can hang for minutes. A line can be ticked twice without harm. */
const inTime = (answer: Promise<ActionResult>) =>
	Promise.race([
		answer,
		new Promise<ActionResult>((resolve) =>
			setTimeout(
				() =>
					resolve({ type: 'error', status: 503, error: { status: 503, message: 'No answer.' } }),
				patience
			)
		)
	]);

/**
 * Ticks on the shopping list, for a store with a bad connection: a line moves at once, and what
 * was tapped is kept on the phone until the server answered, also when the page is closed.
 */
export class Taps {
	waiting = $state<Record<string, Tap>>({});
	/** The last try got no answer. */
	lost = $state(false);
	#sending = false;
	#timer: ReturnType<typeof setTimeout> | undefined;

	/** Sends what was left from before, and tries again whenever there may be a connection. */
	start() {
		if (!browser) return;
		try {
			this.waiting = JSON.parse(localStorage.getItem(kept) ?? '{}') as Record<string, Tap>;
		} catch {
			// Nothing readable is nothing waiting.
		}
		void this.send();
		const again = () => document.visibilityState === 'visible' && void this.send();
		addEventListener('online', again);
		document.addEventListener('visibilitychange', again);
		return () => {
			clearTimeout(this.#timer);
			removeEventListener('online', again);
			document.removeEventListener('visibilitychange', again);
		};
	}

	isTicked = (line: { id: string; tickedAt: string | null }) =>
		this.waiting[line.id]?.ticked ?? line.tickedAt !== null;

	get count() {
		return Object.keys(this.waiting).length;
	}

	tap(id: string, ticked: boolean, location: string | null) {
		this.waiting[id] = { ticked, location, at: Date.now() };
		this.#keep();
		void this.send();
	}

	#keep(done?: Map<string, number>) {
		const left = Object.entries(this.waiting).filter(([id, tap]) => done?.get(id) !== tap.at);
		try {
			localStorage.setItem(kept, JSON.stringify(Object.fromEntries(left)));
		} catch {
			// Full or blocked: it is still sent while the page is open.
		}
	}

	#retry() {
		this.lost = true;
		this.#timer = setTimeout(() => void this.send(), retryEvery);
	}

	async send() {
		if (this.#sending) return;
		this.#sending = true;
		clearTimeout(this.#timer);
		/** Which tap of a line the server has. */
		const done = new Map<string, number>();
		try {
			for (;;) {
				const next = Object.entries(this.waiting).find(([id, tap]) => done.get(id) !== tap.at);
				if (!next) break;
				const [id, tap] = next;
				const result = await inTime(
					postAction(`/food/shopping?/${tap.ticked ? 'tick' : 'untick'}`, {
						id,
						...(tap.ticked && tap.location ? { location: tap.location } : {})
					})
				);
				if (unanswered(result)) return this.#retry();
				done.set(id, tap.at);
				this.#keep(done);
				if (result.type !== 'success')
					showToast(problemText(result, true, "Couldn't save that line. Try again."));
			}
			this.lost = false;
			if (!done.size) return;
			// A line stays where it was put until the list says the same.
			if (!(await refreshKitchen())) return this.#retry();
			for (const [id, at] of done) if (this.waiting[id]?.at === at) delete this.waiting[id];
		} finally {
			this.#sending = false;
		}
		if (this.count) void this.send();
	}
}
