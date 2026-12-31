/**
 * The workout in progress as every screen shows it: in the bar above the tabs and in a small window
 * on top of other apps. The last answer that came in counts, from the shell or from the workout.
 */
import type { ActionResult } from '$app/forms';
import { createContext, mount, unmount } from 'svelte';
import { nudge, say } from '#lib/cues/speaker.svelte.js';
import { cueText } from '#lib/cues/templates.js';
import { postAction } from '#lib/ui/action.js';
import { refreshQuietly } from '#lib/ui/connection.svelte.js';
import { showToast } from '#lib/ui/toast.svelte.js';
import { endOf, standAt, type Clock } from './live.js';
import LiveCard from './LiveCard.svelte';

export type Going = Clock & { id: string; title: string };
type Source = { workout: Going | null; now: number };

/** Chrome and Edge on a computer: a window that stays on top of the others. */
type Pinning = { requestWindow(size: { width: number; height: number }): Promise<Window> };
const pinning = () =>
	(window as Window & { documentPictureInPicture?: Pinning }).documentPictureInPicture;

export class LiveWorkout {
	#source: () => Source;
	/** The workout screen sets this after every change; the shell's next read replaces it. */
	workout = $derived.by(() => this.#source().workout);
	#ticked = $state<number | null>(null);
	now = $derived.by(() => this.#ticked ?? this.#source().now);
	stand = $derived(this.workout && standAt(this.workout, this.now));
	/** It was left, and this is when it really ended. */
	endedAt = $derived(endOf(this.workout, this.stand));
	/** This browser can keep it on top of other windows. */
	canPin = $state(false);
	#pinned = $state.raw<Window | null>(null);
	pinned = $derived(!!this.#pinned);
	#said = '';

	/** `here`: the workout screen is open, which speaks for itself. */
	constructor(source: () => Source, here: () => boolean) {
		this.#source = source;
		const going = $derived(!!this.workout);
		$effect(() => {
			this.canPin = !!pinning();
			if (!going) return void this.#pinned?.close();
			const tick = () => (this.#ticked = Date.now());
			tick();
			const id = setInterval(tick, 500);
			return () => clearInterval(id);
		});
		$effect(() => {
			const rest = this.stand?.rest;
			if (!rest || rest.passed < rest.seconds || this.#said === rest.startedAt) return;
			this.#said = rest.startedAt;
			if (here()) return;
			const due = Date.parse(rest.startedAt) + rest.seconds * 1000;
			const next = this.workout?.live?.next;
			nudge(due);
			say(
				'restDone',
				next ? cueText('restDone', { n: next.round, total: next.rounds }) : null,
				due
			);
		});
	}

	/** Ready or going on, from any screen. It shows at once, and goes back when it didn't work. */
	async change(change: 'ready' | 'goOn') {
		const before = this.workout;
		if (!before) return;
		if (change === 'ready' && before.live)
			this.workout = { ...before, live: { ...before.live, rest: null } };
		const result = await postAction('/train/workout?/clock', {
			workoutSessionId: before.id,
			change
		});
		const clock = clockIn(result);
		this.workout = clock ? { ...before, ...clock } : before;
		// An open workout screen shows it too. Without an answer, the shell knows what is true.
		await refreshQuietly('coach:workout', ...(clock ? [] : ['coach:agenda']));
		if (!clock) showToast("Couldn't change the workout. Try again.");
	}

	/** Opens the small window, or closes it. */
	async pin() {
		if (this.#pinned) return this.#pinned.close();
		const opened = await pinning()
			?.requestWindow({ width: 340, height: 132 })
			.catch(() => null);
		if (!opened) return showToast("The small window didn't open. Try again.");
		const { documentElement: root, head, body } = opened.document;
		root.lang = document.documentElement.lang;
		const { appearance } = document.documentElement.dataset;
		if (appearance) root.dataset.appearance = appearance;
		opened.document.title = 'Workout';
		for (const sheet of document.querySelectorAll('style, link[rel="stylesheet"]'))
			head.append(sheet.cloneNode(true));
		const card = mount(LiveCard, { target: body, props: { live: this, pinned: true } });
		this.#pinned = opened;
		opened.addEventListener('pagehide', () => {
			void unmount(card);
			this.#pinned = null;
		});
	}
}

const clockIn = (result: ActionResult) =>
	result.type === 'success'
		? (result.data?.clock as Pick<Clock, 'live' | 'pausedSec'> | undefined)
		: undefined;

export const [liveWorkout, setLiveWorkout] = createContext<LiveWorkout>();
