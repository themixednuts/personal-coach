import { Effect } from 'effect';
import { readDevices } from '#lib/server/devices.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { readReceived } from '#lib/server/health.js';
import type { PageServerLoad } from './$types.js';

/** Settings > Apple Health: what Shortcuts last sent, and how to set it up. */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	event.depends('coach:health');
	const [received, devices] = await runLoad(
		event,
		Effect.all([whenAvailable(readReceived), readDevices], { concurrency: 'unbounded' })
	);
	return {
		/** Null when coach-server didn't answer: unknown, not "nothing". */
		received,
		keys:
			devices.kind === 'ready'
				? devices.list.devices.filter((device) => device.platform === 'appleHealth')
				: null,
		now: devices.now,
		origin: event.url.origin
	};
};
