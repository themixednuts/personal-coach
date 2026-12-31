import { Effect } from 'effect';
import { runAction } from '#lib/server/effect/sveltekit.js';
import { saveGoalSection } from '#lib/server/goals.js';
import { markSetup } from '#lib/server/setup.js';
import type { Actions } from './$types.js';

/** Feet and inches as the goal's inches; blank when both are. Anything else is left to be refused. */
function inches(form: FormData) {
	const [feet, rest] = ['feet', 'inches'].map((name) =>
		String(form.get(name) ?? '')
			.trim()
			.replace(',', '.')
	);
	if (!feet && !rest) return '';
	return String(Number(feet || 0) * 12 + Number(rest || 0));
}

export const actions: Actions = {
	save: (event) =>
		saveGoalSection(event, (input, form) => {
			const sex = form.get('sex');
			return {
				...input,
				heightIn: inches(form),
				birthYear: String(form.get('birthYear') ?? ''),
				sex: sex === 'female' || sex === 'male' ? sex : null
			};
		}),

	/** Not asked again. It can still be answered here. */
	never: (event) =>
		runAction(event, Effect.as(markSetup({ aboutYou: 'dismissed' }), { saved: true as const }), {
			redirectTo: () => '/goals/targets',
			redirectEnhanced: true,
			failure: () => ({ message: "Couldn't save. Try again.", input: null })
		})
};
