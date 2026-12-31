import { number, pick, saveSection } from '#lib/server/plan-edit.js';
import type { Actions } from './$types.js';

export const actions: Actions = {
	save: (event) =>
		saveSection(event, (current, form) => ({
			...current,
			units: pick(form.get('units'), ['lb', 'kg'], current.units),
			defaultRestSec: number(form.get('defaultRestSec')),
			pauseAfterMin: number(form.get('pauseAfterMin')),
			includeWarmup: form.get('includeWarmup') === 'on'
		}))
};
