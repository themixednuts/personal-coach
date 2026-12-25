import type { Plan } from '#lib/server/plan.js';
import { monthDay } from '#lib/dates.js';

export type Target = Plan['targets'][number];

/** Moves people most often want a number on, by their id in the exercise library. */
export const commonTargets = [
	{ id: 'pullups', name: 'Pull-ups' },
	{ id: 'pushups', name: 'Push-ups' },
	{ id: 'barbell-squat', name: 'Squat' },
	{ id: 'barbell-deadlift', name: 'Deadlift' },
	{ id: 'barbell-bench-press-medium-grip', name: 'Bench press' },
	{ id: 'plank', name: 'Plank' }
] as const;

/** "10 in a row by Jun 1": the number and the day, as far as they are set. */
export function targetText({ measure, by }: Target) {
	const what = !measure
		? 'Get better at it'
		: measure.kind === 'reps'
			? `${measure.reps} in a row`
			: measure.kind === 'load'
				? `${measure.weight} ${measure.unit} x ${measure.reps}`
				: `${measure.seconds} s`;
	return by ? `${what} by ${monthDay(`${by}T12:00`)}` : what;
}
