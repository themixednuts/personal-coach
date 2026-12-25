import { Effect } from 'effect';
import { isGroup } from '#lib/foods-avoided.js';
import { runAction } from '#lib/server/effect/sveltekit.js';
import { saveGoalSection } from '#lib/server/goals.js';
import { markSetup } from '#lib/server/setup.js';
import type { Actions } from './$types.js';

export const actions: Actions = {
	// The API rejects more than 8 with "Choose up to 8 cuisines."; that message is shown as is.
	save: (event) =>
		saveGoalSection(event, (input, form) => ({
			...input,
			avoidFoods: [
				...form.getAll('avoid').map(String).filter(isGroup),
				...String(form.get('avoidOther') ?? '').split(/[,\n]/)
			],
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
