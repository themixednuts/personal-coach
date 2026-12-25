import { fullDate, plusDays } from '#lib/dates.js';

/** The CDC's "gradual, steady" weight loss is about 1 to 2 lb a week. */
export const steadyLbAWeek = 2;
export const paceSource = 'https://www.cdc.gov/healthy-weight-growth/losing-weight/index.html';

const days = (from: string, to: string) =>
	Math.round((Date.parse(`${to}T00:00Z`) - Date.parse(`${from}T00:00Z`)) / 86_400_000);

export type Pace = { text: string; fast: boolean };

/**
 * What a target weight asks for each week, from the last weight logged. Null while something is
 * unknown: nothing is guessed.
 */
export function weightPace(input: {
	now: number | null;
	target: number | null;
	by: string | null;
	today: string;
}): Pace | null {
	const { now, target, by, today } = input;
	if (now === null || !target) return null;
	const gap = now - target;
	if (gap <= 0) return { text: `You're at ${now} lb, already there.`, fast: false };
	const lb = `${Math.round(gap * 10) / 10} lb to go`;
	if (!by) return { text: `${lb}.`, fast: false };
	const left = days(today, by);
	if (left <= 0) return { text: `${lb}. That date has passed.`, fast: false };
	const weekly = gap / (left / 7);
	const rate = `${lb}, about ${Math.round(weekly * 10) / 10} lb a week`;
	if (weekly <= steadyLbAWeek) return { text: `${rate}.`, fast: false };
	const steady = plusDays(today, Math.ceil((gap / steadyLbAWeek) * 7));
	return {
		text: `${rate}. That's faster than the steady 1 to 2 lb. At 2 lb a week you'd get there around ${fullDate(`${steady}T12:00`)}.`,
		fast: true
	};
}

/** Two goals that pull against each other are said as they are, not hidden. */
export const withFatLoss = (goal: string | null) =>
	goal === 'muscleGrowth'
		? 'Losing fat and growing muscle pull against each other. Expect muscle to come slower, and judge training by the strength you keep.'
		: goal === 'strength'
			? 'While you lose fat, holding your strength counts as progress, so your plan waits longer before it changes a lift that stands still.'
			: null;
