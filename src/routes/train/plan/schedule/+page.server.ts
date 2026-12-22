import { number, saveSection } from '#lib/server/plan-edit.js';
import type { Actions } from './$types.js';

export const actions: Actions = {
	save: (event) =>
		saveSection(event, (current, form) => ({
			...current,
			daysPerWeek: number(form.get('daysPerWeek')),
			preferredDays: form.getAll('preferredDays').map(String),
			sessionMinutes: number(form.get('sessionMinutes'))
		}))
};
