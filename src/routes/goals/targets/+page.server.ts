import { saveGoalSection } from '#lib/server/goals.js';
import type { Actions } from './$types.js';

/** The fields write "2,300". */
const plain = (value: FormDataEntryValue | null) => String(value ?? '').replaceAll(',', '');

export const actions: Actions = {
	save: (event) =>
		saveGoalSection(event, (input, form) => ({
			...input,
			calories: plain(form.get('calories')),
			proteinG: plain(form.get('proteinG')),
			fatG: plain(form.get('fatG'))
		}))
};
