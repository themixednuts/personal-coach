import { pushState, replaceState } from '$app/navigation';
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
	}
	get open() {
		return this.#plain || page.state.sheet === this.#name;
	}
	set open(open: boolean) {
		if (open === this.open) return;
		if (!open) {
			void this.close();
			return;
		}
		const state = { ...page.state, sheet: this.#name };
		try {
			if (page.state.sheet) replaceState('', state);
			else pushState('', state);
		} catch {
			this.#plain = true;
		}
	}
	/** Done once the page is back at its own step: a refresh started before that is dropped. */
	close(): Promise<void> {
		this.#plain = false;
		if (!this.open) return Promise.resolve();
		return new Promise((resolve) => {
			// After SvelteKit's own listener.
			addEventListener('popstate', () => setTimeout(resolve), { once: true });
			history.back();
		});
	}
}
