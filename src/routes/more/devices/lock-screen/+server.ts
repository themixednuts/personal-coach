import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { readLiveTimer } from '#lib/server/live-timer.js';
import { readNotified } from '#lib/server/notifications.js';
import type { RequestHandler } from './$types.js';

/** What the lock screen shows of a workout: the live timer, or notifications in which browsers. */
export const GET: RequestHandler = (event) =>
	runEndpoint(
		event,
		Effect.map(
			Effect.all([readLiveTimer, readNotified], { concurrency: 'unbounded' }),
			([timer, devices]) =>
				Response.json(
					{ timer, browsers: devices.map(({ id }) => id) },
					{ headers: { 'cache-control': 'private, no-store' } }
				)
		)
	);
