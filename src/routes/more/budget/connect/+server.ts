import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { startConnection } from '#lib/server/money/api.js';
import type { RequestHandler } from './$types.js';

/**
 * Connect (or reconnect) the budget: coach-server starts the sign-in (discovery, registration,
 * PKCE) and the browser goes to the budget's own consent page. An endpoint, not a form action,
 * because SvelteKit actions can't redirect to another origin. A refusal comes back to Settings ›
 * Budget with the server's message.
 */
export const POST: RequestHandler = (event) => {
	const { url, request } = event;
	const origin = request.headers.get('origin');
	if (origin && origin !== url.origin) return new Response('Same-origin only.', { status: 403 });
	const redirectUri = new URL('/money/connect/callback', url.origin).href;
	return runEndpoint(
		event,
		Effect.map(startConnection(redirectUri), (started) => {
			const location =
				started.kind === 'redirect'
					? started.authorizeUrl
					: `/more/budget?connectError=${encodeURIComponent(started.message)}`;
			return new Response(null, {
				status: 303,
				headers: { location, 'cache-control': 'private, no-store' }
			});
		})
	);
};
