import { pick, saveSection } from '#lib/server/plan-edit.js';
import type { Plan } from '#lib/server/plan.js';
import type { Actions } from './$types.js';

export const actions: Actions = {
	save: (event) =>
		saveSection(event, (current, form) => ({
			...current,
			goal: pick(
				form.get('goal'),
				['strength', 'muscleGrowth', 'general', 'endurance'],
				current.goal
			),
			experience: (form.get('experience') || null) as Plan['experience'],
			splitMode: pick(
				form.get('splitMode'),
				['automatic', 'fullBody', 'upperLower', 'pushPullLegs'],
				current.splitMode
			),
			focus: (form.get('focus') || null) as Plan['focus']
		}))
};
