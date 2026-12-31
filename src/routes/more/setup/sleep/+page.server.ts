import { Effect, Schema } from 'effect';
import { decodeForm } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { markSetup } from '#lib/server/setup.js';
import { forgetSleep, readSleep, saveSleep } from '#lib/server/sleep.js';
import type { Actions, PageServerLoad } from './$types.js';

/** Where the question was asked, to go back to. */
const origin = (url: URL) => {
	const from = url.searchParams.get('from');
	return from === '/' || from === '/food' ? from : '/more/setup';
};
const labels = { '/': 'Today', '/food': 'Food', '/more/setup': 'Your setup' };

export const load: PageServerLoad = async (event) => {
	const href = origin(event.url);
	return {
		sleep: await runLoad(event, readSleep, {
			unavailable: 'Your usual sleep is unavailable. Reload to try again.'
		}),
		back: { href, label: labels[href] }
	};
};

const Hours = Schema.Struct({ asleep: Schema.String, awake: Schema.String });
const failed = "Couldn't save that. Try again.";
const here = (event: { url: URL }) => {
	const from = event.url.searchParams.get('from');
	return `/more/setup/sleep${from ? `?from=${encodeURIComponent(from)}` : ''}`;
};

export const actions: Actions = {
	save: async (event) => {
		const form = await event.request.formData();
		const input = {
			asleep: String(form.get('asleep') ?? ''),
			awake: String(form.get('awake') ?? '')
		};
		return runAction(
			event,
			Effect.as(Effect.flatMap(decodeForm(Hours)(form), saveSleep), { saved: true as const }),
			{
				redirectTo: () => origin(event.url),
				redirectEnhanced: true,
				failure: (problem) => ({
					input,
					message:
						problem.status === 422 ? (Object.values(problem.fields)[0] ?? problem.message) : failed
				})
			}
		);
	},
	off: (event) =>
		runAction(event, Effect.as(saveSleep(null), { saved: true as const }), {
			redirectTo: () => here(event),
			failure: () => ({ input: null, message: failed })
		}),
	/** Forgets the owner's times or the switch, so Apple Health's count again. */
	learn: (event) =>
		runAction(event, Effect.as(forgetSleep, { saved: true as const }), {
			redirectTo: () => here(event),
			failure: () => ({ input: null, message: failed })
		}),
	/** From the question on Today or in the diary. */
	never: (event) =>
		runAction(event, Effect.as(markSetup({ sleep: 'dismissed' }), { saved: true as const }), {
			redirectTo: () => origin(event.url),
			redirectEnhanced: true,
			failure: () => ({ input: null, message: failed })
		})
};
