import { saveGoalSection } from '#lib/server/goals.js';
import type { Actions } from './$types.js';

export const actions: Actions = {
	// The API rejects more than 8 with "Choose up to 8 cuisines."; that message is shown as is.
	save: (event) =>
		saveGoalSection(event, (input, form) => ({
			...input,
			cuisinePreferences: [...new Set(form.getAll('cuisine').map(String))]
		}))
};
