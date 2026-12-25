import { pick, saveSection } from '#lib/server/plan-edit.js';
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
	/** The areas that are on, each with how careful to be. One turned off stays, as inactive. */
	save: (event) =>
		saveSection(event, (current, form) => ({
			...current,
			limitations: regions.flatMap((region): Limitation[] => {
				const existing = current.limitations.find((l) => l.region === region);
				if (!form.getAll('region').includes(region))
					return existing ? [{ ...existing, active: false }] : [];
				const severity = pick(form.get(`severity:${region}`), severities, 'modify');
				const note = String(form.get(`note:${region}`) ?? '').trim() || null;
				return [{ region, severity, active: true, note }];
			})
		}))
};
