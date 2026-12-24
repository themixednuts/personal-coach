import { invalidate, invalidateAll } from '$app/navigation';

/**
 * Whether the server answers. SvelteKit replaces the page when a refresh gets no answer: with the
 * browser's "no internet" page, or this app's error page, and what was being typed is gone. So a
 * screen that refreshes itself asks first, and keeps what it shows while there is no answer.
 */
export const connection = $state<{ lost: boolean }>({ lost: false });

const patience = 5000;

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

/** Refreshes these parts of the page (`all`: every part), or leaves it alone without an answer. */
export async function refreshQuietly(...what: string[]) {
	if (!(await reachable())) return false;
	await (what.includes('all') ? invalidateAll() : Promise.all(what.map((key) => invalidate(key))));
	return true;
}
