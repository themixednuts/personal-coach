import { Effect } from 'effect';
import { readDevices } from '#lib/server/devices.js';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import type { RequestHandler } from './$types.js';

/**
 * The device list again, while Settings > Devices waits for a device to use its code. Separate
 * from the page's load, so a failed check can't replace the page and lose the code on it.
 */
export const GET: RequestHandler = (event) =>
	runEndpoint(
		event,
		Effect.map(readDevices, (answer) =>
			Response.json(answer, { headers: { 'cache-control': 'private, no-store' } })
		)
	);
