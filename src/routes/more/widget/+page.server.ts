import { readDevices } from '#lib/server/devices.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import type { PageServerLoad } from './$types.js';

/** Settings > iPhone widget: whether one asks for anything, and how to set it up. */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	event.depends('coach:widget');
	const devices = await runLoad(event, readDevices);
	return {
		/** Null when coach-server didn't answer: unknown, not "none". */
		keys:
			devices.kind === 'ready'
				? devices.list.devices.filter((device) => device.platform === 'widget')
				: null,
		origin: event.url.origin
	};
};
