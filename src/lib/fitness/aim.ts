/** Today's target of an exercise, written out: what to lift and how often. */
import type { PlannedExercise } from '#lib/server/plan.js';
import { dose } from './labels.js';
import type { LoadMode } from './sets.js';
import { fromLb, type LoadUnit } from './units.js';

type Planned = Pick<
	PlannedExercise,
	'aim' | 'sets' | 'prescription' | 'prescriptionRule' | 'perSide' | 'version'
>;

/** On a bodyweight move a load is added to the body, or below zero taken off it. */
export function aimMode(planned: Planned, equipment: readonly string[]): LoadMode {
	const load = planned.aim?.loadLb ?? null;
	if (load === null) return null;
	if (load < 0) return 'assisted';
	const ofBody =
		planned.prescriptionRule === 'unloaded' ||
		planned.prescriptionRule === 'isometric' ||
		equipment.includes('pullUpBar');
	return ofBody ? 'added' : null;
}

/** What each set should get: "3 × 10", "10, 10, 9", "3 × 6–12" until something was logged. */
export function setsText({ aim, sets, prescription }: Planned) {
	if (!aim?.amounts.length) return `${sets} × ${dose(prescription)}`;
	const hold = prescription.kind === 'seconds' ? ' s' : '';
	const [first] = aim.amounts;
	return aim.amounts.every((n) => n === first)
		? `${aim.amounts.length} × ${first}${hold}`
		: `${aim.amounts.join(', ')}${hold}`;
}

/** "35 lb", "+10 lb", "20 lb of help", "one up from 35 lb". Empty without a load. */
export function loadAim(planned: Planned, equipment: readonly string[], unit: LoadUnit) {
	const load = planned.aim?.loadLb ?? null;
	if (load === null) return '';
	const mode = aimMode(planned, equipment);
	const text = `${mode === 'added' ? '+' : ''}${fromLb(Math.abs(load), unit)} ${unit}${mode === 'assisted' ? ' of help' : ''}`;
	const step = planned.aim?.step;
	return step ? `one ${step} from ${text}` : text;
}

/** Today's target: "3 × 10 · 35 lb · each side". */
export const targetText = (planned: Planned, equipment: readonly string[], unit: LoadUnit) =>
	[setsText(planned), loadAim(planned, equipment, unit), ...howText(planned)]
		.filter(Boolean)
		.join(' · ');

/** How it is done, when that isn't plain: "each side", "3 seconds down", "only lowering". */
export function howText({ perSide, version }: Planned) {
	return [
		version === 'lowering' ? 'only lowering' : version === 'slow' ? '3 seconds down' : '',
		perSide ? 'each side' : ''
	].filter(Boolean);
}
