import { browser } from '$app/env';
import { invalidate, refreshAll } from '$app/navigation';

/**
 * Whether the server answers. SvelteKit replaces the page when a refresh gets no answer: with the
 * browser's "no internet" page, or this app's error page, and what was being typed is gone. So a
 * screen that refreshes itself asks first, and keeps what it shows while there is no answer.
 */
export const connection = $state<{ lost: boolean }>({ lost: false });

const patience = 5000;

/** The router drops a refresh that a step of the history overtakes: a sheet opened or closed. */
let steps = 0;
export const tookStep = () => steps++;
if (browser) addEventListener('popstate', tookStep);

export async function reachable() {
	try {
		const answer = await fetch('/api/up', {
			cache: 'no-store',
			signal: AbortSignal.timeout(patience)
		});
		connection.lost = !answer.ok;
	} catch {
		connection.lost = true;
	}
	return !connection.lost;
}

/**
 * Refreshes these parts of the page (`all`: every part), or leaves it alone without an answer.
 * An open sheet and the step of a cook stay: a plain `invalidate` would empty `page.state`.
 */
export async function refreshQuietly(...what: string[]) {
	if (!(await reachable())) return false;
	let started: number;
	do {
		started = steps;
		await (what.includes('all')
			? refreshAll()
			: Promise.all(what.map((key) => invalidate(key, true))));
	} while (started !== steps);
	return true;
}
