import { Effect } from 'effect';
import { createHealthKey, readDevices } from '#lib/server/devices.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { readReceived } from '#lib/server/health.js';
import type { Actions, PageServerLoad } from './$types.js';

/** Settings > Apple Health: what an iPhone last sent, and how to set it up. */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	event.depends('coach:health');
	const [mail, devices] = await runLoad(
		event,
		Effect.all([whenAvailable(readReceived), readDevices], { concurrency: 'unbounded' })
	);
	return {
		/** Null when coach-server didn't answer: unknown, not "nothing". */
		mail,
		keys:
			devices.kind === 'ready'
				? devices.list.devices.filter((device) => device.platform === 'appleHealth')
				: null,
		now: devices.now,
		origin: event.url.origin
	};
};

export const actions: Actions = {
	/** The key is only ever in this answer: a redirect could carry it only in a URL or a cookie. */
	key: (event) =>
		runAction(
			event,
			Effect.map(createHealthKey, ({ token }) => ({ key: token })),
			{
				unavailable: "Couldn't create a key. Try again.",
				failure: ({ message }) => ({ message })
			}
		)
};
