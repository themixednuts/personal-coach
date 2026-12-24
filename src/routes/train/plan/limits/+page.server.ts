import { saveSection } from '#lib/server/plan-edit.js';
import type { Plan } from '#lib/server/plan.js';
import type { Actions } from './$types.js';

type Limitation = Plan['limitations'][number];
const regions: Limitation['region'][] = [
	'lowerBack',
	'shoulder',
	'knee',
	'wristElbow',
	'hipAnkle',
	'neck'
];
const severities: Limitation['severity'][] = ['modify', 'avoidLoading'];

export const actions: Actions = {
	/** One choice per region: off, modify or avoidLoading. Off keeps a known region as inactive. */
	save: (event) =>
		saveSection(event, (current, form) => ({
			...current,
			limitations: regions.flatMap((region): Limitation[] => {
				const value = form.get(`limit:${region}`) as Limitation['severity'] | null;
				const existing = current.limitations.find((l) => l.region === region);
				if (value && severities.includes(value))
					return [{ region, severity: value, active: true, note: existing?.note ?? null }];
				return existing ? [{ ...existing, active: false }] : [];
			})
		}))
};
