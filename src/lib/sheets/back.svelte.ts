import { browser } from '$app/env';
import { afterNavigate, pushState, replaceState } from '$app/navigation';
import { page } from '$app/state';
import { untrack } from 'svelte';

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
	/** A step was just added, which `page.state` hasn't heard of yet. */
	#entering = false;
	/** Whether the page has arrived: before that the router takes no steps. */
	ready = false;

	constructor() {
		// After SvelteKit's own listener.
		if (browser) addEventListener('popstate', () => setTimeout(() => (this.state = page.state)));
	}

	/** Call while a component that reads `state` is being set up. */
	follow() {
		afterNavigate(() => {
			// A reload shows no sheet, but the browser's history would still know of the open one.
			if (!this.ready) replaceState('', {});
			this.ready = true;
			// A link to `#id` opened its sheet a moment ago.
			if (!this.#entering) this.state = page.state;
		});
	}

	/** Adds a step, or changes this one. Only once `ready`. */
	enter(url: string, change: App.PageState, replace = false) {
		const state = { ...this.state, ...change };
		if (replace) replaceState(url, state);
		else pushState(url, state);
		this.state = state;
		this.#entering = true;
		setTimeout(() => (this.#entering = false));
	}
}
export const here = new Here();

/**
 * Whether a sheet is open, as a step of the browser's history: Back closes it and stays on the
 * page. Use as `bind:open={sheet.open}`. One sheet of a page is open at a time; opening another
 * takes the first one's place.
 */
export class BackSheet {
	/** Opened while the page was still arriving (a reload, a typed address): not in the history. */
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
		// The shared sheet opens itself in an effect, which would run again at every close.
		if (open === untrack(() => this.open)) return;
		if (!open) {
			// The shared sheet closes the server's open dialog to make a modal of it, and hears of
			// that close when it is open again.
			const said = window.event;
			if (said?.type === 'close' && (said.target as HTMLDialogElement).open) return;
			void this.close();
			return;
		}
		if (here.ready) untrack(() => here.enter('', { sheet: this.#name }, !!here.state.sheet));
		else this.#plain = true;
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
