import { browser } from '$app/env';
import { afterNavigate, pushState, replaceState } from '$app/navigation';
import { page } from '$app/state';

declare global {
	namespace App {
		interface PageState {
			/** The sheet opened on this page, so Back closes it. */
			sheet?: string;
		}
	}
}

/**
 * The state of the current step of the browser's history. `page.state` is that too, until any
 * refresh empties it, and the shell refreshes the agenda every minute: an open sheet would close
 * and a cook go back to its first step. This one changes only when the history does.
 */
class Here {
	state = $state.raw<App.PageState>({});

	constructor() {
		// After SvelteKit's own listener.
		if (browser) addEventListener('popstate', () => setTimeout(() => (this.state = page.state)));
	}

	/** Call while a component that reads `state` is being set up. */
	follow() {
		afterNavigate(() => {
			this.state = page.state;
		});
	}

	/** Adds a step, or changes this one. Throws while the router isn't ready. */
	enter(url: string, change: App.PageState, replace = false) {
		const state = { ...this.state, ...change };
		if (replace) replaceState(url, state);
		else pushState(url, state);
		this.state = state;
	}
}
export const here = new Here();

/**
 * Whether a sheet is open, as a step of the browser's history: Back closes it and stays on the
 * page. Use as `bind:open={sheet.open}`. One sheet of a page is open at a time; opening another
 * takes the first one's place.
 */
export class BackSheet {
	/** Opened before the router was ready (a link to `#id` from elsewhere): not in the history. */
	#plain = $state(false);
	#name: string;
	constructor(name: string) {
		this.#name = name;
		here.follow();
	}
	get open() {
		return this.#plain || here.state.sheet === this.#name;
	}
	set open(open: boolean) {
		if (open === this.open) return;
		if (!open) {
			void this.close();
			return;
		}
		try {
			here.enter('', { sheet: this.#name }, !!here.state.sheet);
		} catch {
			this.#plain = true;
		}
	}
	/** Done once the page is back at its own step: a refresh started before that is dropped. */
	close(): Promise<void> {
		this.#plain = false;
		if (!this.open) return Promise.resolve();
		return new Promise((resolve) => {
			// After `here` has heard of it too.
			addEventListener('popstate', () => setTimeout(resolve), { once: true });
			history.back();
		});
	}
}
