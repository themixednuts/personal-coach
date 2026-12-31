import { Effect } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { readEatNow } from '#lib/server/eat-now.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { readFoodList } from '#lib/server/ingredients.js';
import type { PantryItem } from '#lib/server/pantry.js';
import { readSupplements, takeable } from '#lib/server/supplements.js';
import type { Actions, PageServerLoad } from './$types.js';

/** What can be eaten right now, from what is here and what is left of the day. */
export const load: PageServerLoad = async (event) => {
	event.depends('coach:kitchen');
	const [now, taking, foods] = await runLoad(
		event,
		Effect.all([readEatNow, whenAvailable(readSupplements), whenAvailable(readFoodList)], {
			concurrency: 'unbounded'
		}),
		{ unavailable: "Couldn't open what's here to eat. Reload to try again." }
	);
	const shakes = taking ? takeable(taking).items : [];
	return {
		...now,
		foods,
		requestId: crypto.randomUUID(),
		offers: now.offers.map((offer) => ({
			...offer,
			requestId: crypto.randomUUID(),
			/** A shake is logged the way it is anywhere else. */
			shake: offer.kind === 'shake' ? (shakes.find((one) => one.id === offer.id) ?? null) : null
		}))
	};
};

export const actions: Actions = {
	/** One serving: out of the kitchen and into the diary, now. */
	eat: async (event) => {
		const form = await event.request.formData();
		return runAction(
			event,
			Effect.map(
				invokeAction(
					'eat_leftovers',
					{ id: String(form.get('id') ?? ''), servings: 1, ...requestIdOf(form) },
					{ context: owner }
				),
				(result) => ({ item: result.item as PantryItem, message: result.message ?? '' })
			),
			{
				redirectTo: () => '/food#diary',
				failure: (problem) => ({
					message: problem.status < 500 ? problem.message : "Couldn't save. Try again."
				})
			}
		);
	}
};
