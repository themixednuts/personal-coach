import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { readNotified } from '#lib/server/notifications.js';
import type { RequestHandler } from './$types.js';

/** The browsers that get notifications, for one to see whether it still does. */
export const GET: RequestHandler = (event) =>
	runEndpoint(
		event,
		Effect.map(readNotified, (devices) =>
			Response.json(
				devices.map(({ id }) => id),
				{ headers: { 'cache-control': 'private, no-store' } }
			)
		)
	);
