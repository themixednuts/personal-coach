import { Effect } from 'effect';
import { foods, isGone } from '#lib/kitchen/shelf.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { readGoal } from '#lib/server/goals.js';
import { listPantry } from '#lib/server/pantry.js';
import type { LayoutServerLoad } from './$types.js';

const roots = ['/food', '/food/cook', '/food/dinners', '/food/pantry'];

/** How many foods the Pantry sub-tab stands for (only on the Food tabs, where the sub-tabs show). */
export const load: LayoutServerLoad = async (event) => {
	event.depends('coach:kitchen');
	const root = roots.includes(event.url.pathname);
	const [profile, pantry] = await runLoad(
		event,
		Effect.all([whenAvailable(readGoal), root ? whenAvailable(listPantry) : Effect.succeed(null)], {
			concurrency: 'unbounded'
		})
	);
	return {
		/** Cooked dishes in the kitchen, soonest first. */
		leftovers: (pantry ? foods(pantry) : []).flatMap(({ batches }) =>
			batches.filter((item) => item.cookId !== null && !isGone(item))
		),
		subCounts: pantry ? { '/food/pantry': foods(pantry).length } : null,
		/** The owner wants no calorie or protein numbers. */
		numbersOff: profile?.goal.foodNumbersOff ?? false
	};
};
