import type { HandleClientError } from '@sveltejs/kit/hooks';
import { updated } from '$app/state';

/**
 * A page that was open during an update still runs the code from before it, and can fail on what
 * the new server sends. Loading it again is all it takes, so it does that instead of showing an
 * error. The page that comes back is the new version, so this can't repeat.
 */
export const handleError: HandleClientError = async ({ event }) => {
	if (!(await updated.check())) return;
	const to = event.url?.href ?? location.href;
	if (to === location.href) location.reload();
	else location.assign(to);
	// The page is on its way out; an error would only flash by.
	await new Promise(() => {});
};
