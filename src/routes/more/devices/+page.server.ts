import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import {
	cancelPairingCode,
	createPairingCode,
	createHealthKey,
	readDevices,
	removeDevice
} from '#lib/server/devices.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import type { Actions, PageServerLoad } from './$types.js';

const isoTime = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z$/;

/**
 * Settings > Devices: pair an iPhone, Watch or Windows app, create a key for Apple Health
 * data, see what's paired, remove one.
 */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	event.depends('coach:devices');
	// Without JavaScript: when the code just shown expires (not a secret), to say what became of it.
	const check = event.url.searchParams.get('check');
	return {
		answer: await runLoad(event, readDevices),
		check: check && isoTime.test(check) ? check : null
	};
};

export const actions: Actions = {
	/**
	 * The code is only ever in this answer. A plain post renders it in place instead of
	 * redirecting, because a redirect could carry it only in a URL or a cookie.
	 */
	create: (event) =>
		runAction(
			event,
			Effect.map(createPairingCode, ({ code, expiresAt }) => ({
				created: { code, expiresAt, now: Date.now() }
			})),
			{
				unavailable: "Couldn't create a code. Try again.",
				failure: ({ message }) => ({ form: 'code' as const, message })
			}
		),

	/** Like a code, the key is only ever in this answer. */
	key: (event) =>
		runAction(
			event,
			Effect.map(createHealthKey, ({ token }) => ({ key: token })),
			{
				unavailable: "Couldn't create a key. Try again.",
				failure: ({ message }) => ({ form: 'key' as const, message })
			}
		),

	cancel: (event) =>
		runAction(event, Effect.as(cancelPairingCode, { cancelled: true as const }), {
			redirectTo: () => '/more/devices',
			unavailable: "Couldn't cancel the code. Try again.",
			failure: ({ message }) => ({ form: 'code' as const, message })
		}),

	remove: async (event) => {
		const id = String((await event.request.formData()).get('id') ?? '');
		if (!id) return fail(422, { form: 'remove' as const, id, message: 'Choose a device.' });
		return runAction(event, Effect.as(removeDevice(id), { removed: id }), {
			redirectTo: () => '/more/devices',
			unavailable: "Couldn't confirm it was removed. Try again.",
			failure: ({ message }) => ({ form: 'remove' as const, id, message })
		});
	}
};
