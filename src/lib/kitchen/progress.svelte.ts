import type { OpenCook } from '#lib/server/contracts/recipes.js';
import { postAction } from '#lib/ui/action.js';
import { showToast } from '#lib/ui/toast.svelte.js';
import type { TimerChange } from './timers.svelte.js';

declare global {
	namespace App {
		interface PageState {
			/** The step cook mode is at. */
			cookStep?: number;
		}
	}
}

type Change = { step: number } | TimerChange;

const retryAfter = 5000;

/**
 * Saves where a cook is, one change after another, so a reload or another tab picks it up there.
 * Cooking never waits for it: without an answer a change is sent again until it gets through, and
 * sending one twice changes nothing.
 */
export class CookProgress {
	#queue: Change[] = [];
	#sending = false;
	#retry: ReturnType<typeof setTimeout> | undefined;
	#path: () => string;
	#cook: () => string;
	#saved: (cook: OpenCook) => void;

	/** `path` is cook mode's own, `cook` the id to start one with, `saved` hears where it is. */
	constructor(path: () => string, cook: () => string, saved: (cook: OpenCook) => void) {
		this.#path = path;
		this.#cook = cook;
		this.#saved = saved;
	}

	get waiting() {
		return this.#queue.length > 0;
	}

	save(change: Change) {
		// Only the last step matters; the first in the queue may be on its way.
		if ('step' in change)
			this.#queue = this.#queue.filter((c, i) => !('step' in c) || (i === 0 && this.#sending));
		this.#queue.push(change);
		void this.#send();
	}

	stop() {
		clearTimeout(this.#retry);
	}

	async #send() {
		if (this.#sending) return;
		this.#sending = true;
		clearTimeout(this.#retry);
		while (this.#queue.length) {
			const result = await postAction(`${this.#path()}?/progress`, {
				change: JSON.stringify(this.#queue[0]),
				requestId: this.#cook()
			});
			if (result.type === 'error' || (result.type === 'failure' && result.status >= 500)) {
				this.#retry = setTimeout(() => void this.#send(), retryAfter);
				break;
			}
			this.#queue.shift();
			// Refused: too many timers. (409: the cook has ended in another tab, which is fine here.)
			if (result.type === 'failure' && result.status === 422)
				showToast(String(result.data?.message));
			if (result.type === 'success' && !this.#queue.length)
				this.#saved(result.data?.cook as OpenCook);
		}
		this.#sending = false;
	}
}
