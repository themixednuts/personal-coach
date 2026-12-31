/** Today's target of an exercise, written out: what to lift and how often. */
import type { PlannedExercise } from '#lib/server/plan.js';
import { dose } from './labels.js';
import type { LoadMode } from './sets.js';
import { fromLb, type LoadUnit } from './units.js';

type Planned = Pick<
	PlannedExercise,
	| 'aim'
	| 'sets'
	| 'prescription'
	| 'prescriptionRule'
	| 'perSide'
	| 'version'
	| 'untilHard'
	| 'startLb'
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

/** What each set should get: "3 × 10", "2 × 19+" when that is no end, "10, 10, 9". Before anything was logged it is
 * "3 × 6–12", or only "3 sets" when the weight decides how many reps it takes. */
export function setsText({ aim, sets, prescription, untilHard }: Planned) {
	if (!aim?.amounts.length)
		return untilHard ? `${sets} ${sets === 1 ? 'set' : 'sets'}` : `${sets} × ${dose(prescription)}`;
	const end = prescription.kind === 'seconds' ? ' s' : untilHard ? '+' : '';
	const [first] = aim.amounts;
	return aim.amounts.every((n) => n === first)
		? `${aim.amounts.length} × ${first}${end}`
		: aim.amounts.map((n) => `${n}${untilHard ? '+' : ''}`).join(', ') + (end === '+' ? '' : end);
}

/** The target of one set in words, to be said out loud. */
export function spokenTarget({ aim, prescription, untilHard, perSide }: Planned, set = 1) {
	const side = perSide ? ' each side' : '';
	const hard = untilHard ? 'stop with 1 or 2 left' : '';
	const amount = aim?.amounts[set - 1] ?? aim?.amounts.at(-1);
	const { kind, low, high } = prescription;
	const range = low === high ? `${high}` : `${low} to ${high}`;
	if (kind === 'seconds') return `${amount ?? range} seconds${side}`;
	if (amount === undefined)
		return hard ? `as many reps as you can${side}, ${hard}` : `${range} reps${side}`;
	const reps = amount === 1 ? 'rep' : 'reps';
	return [`${amount}${hard ? ' or more' : ''} ${reps}${side}`, hard].filter(Boolean).join(', ');
}

/** "35 lb", "+10 lb", "20 lb of help", "one up from 35 lb". Empty without a load. */
export function loadAim(planned: Planned, equipment: readonly string[], unit: LoadUnit) {
	const load = planned.aim ? planned.aim.loadLb : planned.startLb;
	if (load === null) return '';
	const mode = aimMode(planned, equipment);
	const text = `${mode === 'added' ? '+' : ''}${fromLb(Math.abs(load), unit)} ${unit}${mode === 'assisted' ? ' of help' : ''}`;
	const step = planned.aim?.step;
	return step ? `one ${step} from ${text}` : text;
}

/** The whole target, beside which set of how many it is: "3 × 10 · 35 lb · each side". */
export const targetText = (planned: Planned, equipment: readonly string[], unit: LoadUnit) =>
	(planned.untilHard && !planned.aim?.amounts.length
		? [
				'as many reps as leave 1 or 2',
				loadAim(planned, equipment, unit),
				...howText({ ...planned, untilHard: false })
			]
		: [setsText(planned), loadAim(planned, equipment, unit), ...howText(planned)]
	)
		.filter(Boolean)
		.join(' · ');

/** How it is done, when that isn't plain: "each side", "3 seconds down", "stop with 1 or 2 reps left". */
export function howText({ perSide, version, untilHard }: Planned) {
	return [
		version === 'lowering' ? 'only lowering' : version === 'slow' ? '3 seconds down' : '',
		perSide ? 'each side' : '',
		untilHard ? 'stop with 1 or 2 reps left' : ''
	].filter(Boolean);
}
