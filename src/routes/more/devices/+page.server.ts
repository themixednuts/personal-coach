import { fail } from '@sveltejs/kit';
import { Effect, Option, Schema } from 'effect';
import {
	cancelPairingCode,
	createPairingCode,
	readDevices,
	removeDevice
} from '#lib/server/devices.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import {
	addNotified,
	notificationKey,
	readNotified,
	removeNotified,
	Subscription
} from '#lib/server/notifications.js';
import type { Actions, PageServerLoad } from './$types.js';

const readSubscription = Schema.decodeUnknownOption(Schema.fromJsonString(Subscription));

const notTurnedOn = {
	unavailable: "Couldn't turn them on. Try again.",
	failure: ({ message }: { message: string }) => ({ form: 'notify' as const, message })
};

const isoTime = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z$/;

/**
 * Settings > Devices: pair an iPhone, Watch or Windows app, see what's paired, remove one. And the
 * browsers that get notifications about the workout, which are turned on from there.
 */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	event.depends('coach:devices');
	// Without JavaScript: when the code just shown expires (not a secret), to say what became of it.
	const check = event.url.searchParams.get('check');
	const [answer, notified] = await runLoad(
		event,
		Effect.all([readDevices, whenAvailable(readNotified)], { concurrency: 'unbounded' })
	);
	return {
		answer,
		notified,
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
	},

	/** What a browser needs to subscribe, for the switch on the workout screen. */
	notifyKey: (event) => runAction(event, notificationKey, notTurnedOn),

	notify: async (event) => {
		const form = await event.request.formData();
		const subscription = readSubscription(String(form.get('subscription') ?? ''));
		if (Option.isNone(subscription))
			return fail(422, {
				form: 'notify' as const,
				message: "This browser didn't give a subscription the coach can use."
			});
		const name = String(form.get('name') ?? '');
		return runAction(event, addNotified(name, event.url.origin, subscription.value), notTurnedOn);
	},

	notifyOff: async (event) => {
		const id = String((await event.request.formData()).get('id') ?? '');
		return runAction(event, Effect.as(removeNotified(id), { turnedOff: id }), {
			redirectTo: () => '/more/devices',
			unavailable: "Couldn't turn them off. Try again.",
			failure: ({ message }) => ({ form: 'notify' as const, id, message })
		});
	}
};
