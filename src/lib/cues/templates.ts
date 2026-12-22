/**
 * Spoken cue copy (tech-design-voice §4.2). Every spoken string is one of these templates with
 * its slots filled from existing data only: exercise names, the plan's sets and dose, set
 * numbers, cook steps' text, cue and minutes. No praise, no motivation, no invented coaching.
 * A unit test checks that nothing else can be spoken.
 */
export const templates = {
	restDone: 'Rest done. Set {n} of {total}.',
	nextSet: '{exercise}, set {n} of {total}, {dose}.',
	nextExercise: 'Next: {exercise}, {sets} sets, {dose}.',
	cookStep: 'Step {number} of {count}. {text}',
	cookStepMore: 'Step {number} of {count}. {text} More on screen.',
	cookTimerStart: 'Timer, {minutes} minutes.',
	cookTimerDone: 'Timer done, step {number}.'
} as const;

export type CueId = keyof typeof templates;

/** Fills a template's `{slot}`s. A missing slot leaves the cue unsaid (null), never a guess. */
export function cueText(id: CueId, slots: Record<string, string | number>) {
	let missing = false;
	const text = templates[id].replace(/\{(\w+)\}/g, (_, key: string) => {
		const value = slots[key];
		if (value === undefined || value === '') missing = true;
		return String(value ?? '');
	});
	return missing ? null : text.replace(/\s+/g, ' ').trim();
}

/** A cook step: its text (and cue), or its first sentence then "More on screen." past ~280 characters. */
export function cookStepCue(
	step: { number: number; text: string; cue: string | null },
	count: number
) {
	const full = [step.text.trim(), step.cue?.trim()].filter(Boolean).join(' ');
	if (full.length <= 280) return cueText('cookStep', { number: step.number, count, text: full });
	const first = step.text.match(/^.+?[.!?](\s|$)/)?.[0]?.trim() ?? step.text.slice(0, 200).trim();
	return cueText('cookStepMore', { number: step.number, count, text: first });
}
