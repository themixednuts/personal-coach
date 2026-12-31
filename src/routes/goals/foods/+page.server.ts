import { Effect } from 'effect';
import { isGroup } from '#lib/foods-avoided.js';
import { allowDish, readRefused } from '#lib/server/dinners.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { saveGoalSection } from '#lib/server/goals.js';
import { markSetup } from '#lib/server/setup.js';
import type { Actions, PageServerLoad } from './$types.js';

export const load: PageServerLoad = async (event) => ({
	refused: await runLoad(event, whenAvailable(readRefused))
});

export const actions: Actions = {
	allow: async (event) => {
		const dishId = String((await event.request.formData()).get('dishId') ?? '');
		return runAction(event, Effect.as(allowDish(dishId), { saved: true as const }), {
			redirectTo: () => '/goals/foods',
			failure: () => ({ message: "Couldn't save. Try again.", input: null })
		});
	},

	// The API rejects more than 8 with "Choose up to 8 cuisines."; that message is shown as is.
	save: (event) =>
		saveGoalSection(event, (input, form) => ({
			...input,
			avoidFoods: [
				...form.getAll('avoid').map(String).filter(isGroup),
				...String(form.get('avoidOther') ?? '').split(/[,\n]/)
			],
			eaters: String(form.get('eaters') ?? ''),
			cuisinePreferences: [...new Set(form.getAll('cuisine').map(String))]
		})),

	/** From Cook's question: there is nothing to leave out. */
	nothing: (event) =>
		runAction(event, Effect.as(markSetup({ avoidFoods: 'answered' }), { saved: true as const }), {
			redirectTo: () => '/food/cook',
			redirectEnhanced: true,
			failure: () => ({ message: "Couldn't save. Try again.", input: null })
		})
};
