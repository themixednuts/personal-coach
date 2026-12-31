import type { RequestEvent } from '@sveltejs/kit';
import { Effect } from 'effect';
import { Goal } from './contracts/food.js';
import { CoachConflictError } from './effect/errors.js';
import { readForm } from './effect/form.js';
import { exec, get } from './effect/http.js';
import { runAction } from './effect/sveltekit.js';

export type { Goal } from './contracts/food.js';

export interface GoalInput {
	version: number;
	loseFat: boolean | null;
	weightLb: string;
	weightBy: string;
	heightIn: string;
	exercise: string;
	calories: string;
	proteinG: string;
	fatG: string;
	cuisinePreferences: string[];
	avoidFoods: string[];
	birthYear: string;
	sex: 'female' | 'male' | null;
	foodNumbersOff: boolean;
	eaters: string;
}

export const readGoal = get('/v1/goals', Goal);

/** Saves the whole goal; the server validates the numbers (422) and the version (409). */
export const saveGoal = (input: GoalInput) => exec('PUT', '/v1/goals', input);

const text = (value: number | null) => (value === null ? '' : String(value));

/** The saved goal as PUT inputs, so one screen can change only its own fields. */
export function goalInput(profile: Goal): GoalInput {
	const g = profile.goal;
	return {
		version: profile.version,
		loseFat: g.loseFat,
		weightLb: text(g.weightLb),
		weightBy: g.weightBy ?? '',
		heightIn: text(g.heightIn),
		exercise: g.exercise,
		calories: text(g.calories),
		proteinG: text(g.proteinG),
		fatG: text(g.fatG),
		cuisinePreferences: [...g.cuisinePreferences],
		avoidFoods: [...g.avoidFoods],
		birthYear: text(g.birthYear),
		sex: g.sex,
		foodNumbersOff: g.foodNumbersOff,
		eaters: text(g.eaters)
	};
}

const changedElsewhere = 'Goals changed elsewhere. Reload before saving.';

/**
 * Saves one Goals screen: its posted fields over a fresh read, guarded by the posted version.
 * Enhanced posts stay (autosave); plain posts go back to Goals.
 */
export function saveGoalSection(
	event: Pick<RequestEvent, 'fetch' | 'request'>,
	apply: (input: GoalInput, form: FormData) => GoalInput
) {
	let input: GoalInput | null = null;
	const program = Effect.gen(function* () {
		const form = yield* readForm(event.request);
		const version = form.get('version');
		if (typeof version !== 'string' || !/^\d{1,10}$/.test(version) || Number(version) > 0xffffffff)
			return yield* new CoachConflictError({
				message: changedElsewhere,
				expectedRevision: null,
				actualRevision: null
			});
		const profile = yield* readGoal;
		input = apply({ ...goalInput(profile), version: Number(version) }, form);
		yield* saveGoal(input);
		return { saved: true as const };
	});
	return runAction(event, program, {
		redirectTo: () => '/goals',
		failure: (problem) => ({
			message:
				problem.status === 409
					? changedElsewhere
					: problem.status === 422
						? problem.message
						: "Couldn't save goals. Try again.",
			input
		})
	});
}
