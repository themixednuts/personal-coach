import { fail, type RequestEvent } from '@sveltejs/kit';
import { Effect } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { isCalendarDay } from '#lib/dates.js';
import type { CoachError } from '#lib/server/effect/errors.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import type { CoachApi } from '#lib/server/effect/http.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { typedNumber } from '#lib/server/kitchen-forms.js';
import { today } from '#lib/server/nutrition.js';
import { markSetup } from '#lib/server/setup.js';
import {
	changeSupplement,
	readSupplements,
	restoreSupplement,
	takeable,
	takenText,
	takeSupplement,
	untake,
	type Supplement
} from '#lib/server/supplements.js';
import type { Actions, PageServerLoad } from './$types.js';

const here = '/food/supplements';

/** What the owner takes. The forms here are also on Food, Today and a finished workout. */
export const load: PageServerLoad = async (event) => ({
	today: today(),
	taking: takeable(
		await runLoad(event, readSupplements, {
			unavailable: 'Your shakes and supplements are unavailable. Reload to try again.'
		})
	),
	/** What a plain post just removed. */
	removed: event.url.searchParams.get('removed')
});

const text = (form: FormData, name: string) => String(form.get(name) ?? '').trim();

/** A form of this page: `change` reads it, and a plain post goes back to the screen it was on. */
async function answer<A extends Record<string, unknown>>(
	event: RequestEvent,
	change: (form: FormData) => Effect.Effect<A, CoachError, CoachApi>,
	fallback: string
) {
	const form = await event.request.formData();
	const from = text(form, 'from');
	return runAction(event, change(form), {
		redirectTo: () => (/^\/(?!\/)/.test(from) ? from : here),
		failure: (problem) => ({ message: problem.status < 500 ? problem.message : fallback })
	});
}

/** Since when the owner takes creatine, as pressed or typed. */
function startedOf(form: FormData): Supplement['started'] | undefined {
	const when = text(form, 'when');
	const day = when === 'today' ? today() : text(form, 'day');
	if (when === 'before') return { when };
	return isCalendarDay(day) ? { when: 'on', day } : undefined;
}

export const actions: Actions = {
	/** Logs one, now: as usual, some servings, or an amount in its own unit. */
	take: async (event) => {
		const form = await event.request.clone().formData();
		const amount = typedNumber(text(form, 'amount'));
		const servings = form.has('amount')
			? amount && Math.round((amount / (typedNumber(text(form, 'of')) || 1)) * 1000) / 1000
			: (typedNumber(text(form, 'servings')) ?? 1);
		if (!servings) return fail(422, { message: 'Enter an amount above zero, like 3.' });
		const seen = Number(form.get('seen'));
		return answer(
			event,
			(form) =>
				Effect.map(
					takeSupplement(text(form, 'id'), {
						requestId: requestIdOf(form).requestId ?? crypto.randomUUID(),
						servings,
						...(form.has('seen') && Number.isInteger(seen) ? { seen } : {})
					}),
					(taken) => ({
						taken: { id: taken.id, already: taken.already, text: takenText(taken) }
					})
				),
			"Couldn't log it. Try again."
		);
	},

	untake: (event) =>
		answer(
			event,
			(form) => Effect.as(untake(text(form, 'id')), { untaken: true }),
			"Couldn't take it back. Try again."
		),

	/** Puts a tub that is nearly empty on the shopping list. */
	buy: (event) =>
		answer(
			event,
			(form) =>
				Effect.as(
					invokeAction(
						'add_shopping_item',
						{ name: text(form, 'name'), ...requestIdOf(form) },
						{ context: owner }
					),
					{ listed: true }
				),
			"Couldn't add it to your shopping list. Try again."
		),

	started: async (event) => {
		const started = startedOf(await event.request.clone().formData());
		if (!started) return fail(422, { message: 'Choose the day you started.' });
		return answer(
			event,
			(form) =>
				Effect.gen(function* () {
					const id = text(form, 'id');
					const found = (yield* readSupplements).items.find((item) => item.id === id);
					if (found) {
						const { name, kind, often, parts, version } = found;
						yield* changeSupplement(id, version, { name, kind, often, parts, started });
					}
					return { started: true };
				}),
			"Couldn't save that. Try again."
		);
	},

	restore: (event) =>
		answer(
			event,
			(form) => Effect.as(restoreSupplement(text(form, 'id')), { restored: true }),
			"Couldn't bring it back. Try again."
		),

	/** From the question in Cook: there is nothing to add. */
	none: (event) =>
		runAction(event, Effect.as(markSetup({ supplements: 'dismissed' }), { saved: true }), {
			redirectTo: () => '/food/cook',
			redirectEnhanced: true,
			failure: () => ({ message: "Couldn't save. Try again." })
		})
};
