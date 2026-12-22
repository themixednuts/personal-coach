import { saveGoalSection } from '#lib/server/goals.js';
import type { Actions } from './$types.js';

export const actions: Actions = {
	save: (event) =>
		saveGoalSection(event, (input, form) => ({
			...input,
			calories: String(form.get('calories') ?? ''),
			proteinG: String(form.get('proteinG') ?? ''),
			fatG: String(form.get('fatG') ?? '')
		}))
};
