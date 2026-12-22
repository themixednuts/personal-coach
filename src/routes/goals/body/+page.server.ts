import { saveGoalSection } from '#lib/server/goals.js';
import type { Actions } from './$types.js';

export const actions: Actions = {
	save: (event) =>
		saveGoalSection(event, (input, form) => ({
			...input,
			weightLb: String(form.get('weightLb') ?? ''),
			heightIn: String(form.get('heightIn') ?? ''),
			exercise: String(form.get('exercise') ?? '')
		}))
};
