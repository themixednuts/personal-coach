/** `early` and `over` are the two ways to miss; `right` is what to look for. */
export type Tone = 'early' | 'right' | 'over';
export type Reading = { id: string; tone: Tone; word: string; title: string; text: string };

/** The step a control's position falls in: the first one that reaches it. */
export const pick = <T extends { upTo: number }>(steps: readonly T[], value: number) =>
	steps.find((s) => value <= s.upTo) ?? steps[steps.length - 1];
