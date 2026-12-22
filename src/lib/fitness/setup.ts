/**
 * First run on Fitness: goal → experience & days → place → session length.
 * The plan can't be saved until it has a place, so the first two answers ride along in the URL
 * (plain GET forms, so it works without JavaScript) and the place step saves them all at once.
 */
export const setupSteps = ['goal', 'days', 'place', 'length'] as const;
export type SetupStep = (typeof setupSteps)[number];

/** Page title per step, so the route announcer says where the person is. */
export const setupTitle: Record<SetupStep, string> = {
	goal: 'Goal',
	days: 'Schedule',
	place: 'Place',
	length: 'Session length'
};

export const setupGoals = ['strength', 'muscleGrowth', 'general', 'endurance'] as const;
export const setupExperience = ['beginner', 'intermediate', 'advanced'] as const;
export const setupDays = [2, 3, 4, 5, 6] as const;
export const setupPresets = ['commercialGym', 'homeGym', 'bodyweight'] as const;

export type SetupAnswers = {
	goal: (typeof setupGoals)[number] | null;
	experience: (typeof setupExperience)[number] | null;
	days: number | null;
};

const oneOf = <T extends string>(value: unknown, allowed: readonly T[]) =>
	allowed.includes(value as T) ? (value as T) : null;

/** Answers from a URL query or a posted form; anything unknown is dropped. */
export function readAnswers(source: { get(name: string): unknown }): SetupAnswers {
	const days = Number(source.get('days'));
	return {
		goal: oneOf(source.get('goal'), setupGoals),
		experience: oneOf(source.get('experience'), setupExperience),
		days: (setupDays as readonly number[]).includes(days) ? days : null
	};
}

/** `?setup=…` plus the answers so far, for links between steps. */
export function setupHref(step: SetupStep, answers: SetupAnswers) {
	const query = new URLSearchParams({ setup: step });
	if (answers.goal) query.set('goal', answers.goal);
	if (answers.experience) query.set('experience', answers.experience);
	if (answers.days) query.set('days', String(answers.days));
	return `/train?${query}`;
}
