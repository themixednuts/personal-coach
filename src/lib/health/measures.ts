/**
 * What a day of Apple Health data is made of, in words and numbers. Nothing here judges a value:
 * it is only set beside the owner's own usual range, and what wasn't recorded is never zero.
 */
import { dayLabel, plusDays } from '#lib/dates.js';
import {
	duration,
	healthKinds,
	inWords,
	type DayKind,
	type HealthDay,
	type HealthFacts,
	type HealthMail,
	type UsualMeasure,
	type UsualRange
} from '#lib/health.js';

export type Measure = {
	readonly kind: DayKind;
	readonly title: string;
	/** Bars from zero for what adds up over a day, dots for a level, spans for lowest to highest. */
	readonly chart: 'bars' | 'dots' | 'spans';
	readonly value: (day: HealthDay) => number | null;
	readonly text: (value: number) => string;
	readonly usual: UsualMeasure | null;
};

const whole = (unit: string) => (value: number) =>
	`${Math.round(value).toLocaleString('en-US')}${unit}`;
const minutesText = (value: number) => duration(Math.round(value));

export const measures: readonly Measure[] = [
	{
		kind: 'sleep_analysis',
		title: healthKinds.sleep_analysis,
		chart: 'bars',
		value: (day) => day.sleep?.asleepMin ?? null,
		text: minutesText,
		usual: 'asleepMin'
	},
	{
		kind: 'resting_heart_rate',
		title: healthKinds.resting_heart_rate,
		chart: 'dots',
		value: (day) => day.restingBpm,
		text: whole(' bpm'),
		usual: 'restingBpm'
	},
	{
		kind: 'heart_rate_variability',
		title: healthKinds.heart_rate_variability,
		chart: 'dots',
		value: (day) => day.hrvMs,
		text: whole(' ms'),
		usual: 'hrvMs'
	},
	{
		kind: 'step_count',
		title: healthKinds.step_count,
		chart: 'bars',
		value: (day) => day.steps,
		text: whole(''),
		usual: 'steps'
	},
	{
		kind: 'active_energy',
		title: healthKinds.active_energy,
		chart: 'bars',
		value: (day) => day.activeKcal,
		text: whole(' kcal'),
		usual: 'activeKcal'
	},
	{
		kind: 'apple_exercise_time',
		title: healthKinds.apple_exercise_time,
		chart: 'bars',
		value: (day) => day.exerciseMin,
		text: minutesText,
		usual: 'exerciseMin'
	},
	{
		kind: 'heart_rate',
		title: healthKinds.heart_rate,
		chart: 'spans',
		value: (day) => day.heartRate?.average ?? null,
		text: whole(' bpm'),
		usual: null
	}
];

/** Whether more of this kind may come for this day. A night is only told once it is whole. */
export const isUnfinished = (day: HealthDay, { kind }: Pick<Measure, 'kind'>) =>
	day.unfinished.includes(kind) && !(kind === 'sleep_analysis' && day.sleep);

/** The newest day with a whole value, and today's so far. */
export function latest(days: readonly HealthDay[], measure: Measure, today: string) {
	const day = days.findLast((d) => measure.value(d) !== null && !isUnfinished(d, measure));
	const now = days.find((d) => d.day === today);
	return {
		whole: day ? { day: day.day, value: measure.value(day)! } : null,
		soFar: now && isUnfinished(now, measure) ? measure.value(now) : null
	};
}

/** "Yesterday", "Last night", "Tue, Dec 22", "Night to Tue, Dec 22" */
export function dayWords(day: string, today: string, kind: DayKind) {
	const night = kind === 'sleep_analysis';
	if (day === today) return night ? 'Last night' : 'Today';
	if (night) return `Night to ${dayLabel(day)}`;
	return day === plusDays(today, -1) ? 'Yesterday' : dayLabel(day);
}

export const besideUsual = (value: number, { low, high }: UsualRange) =>
	value < low ? 'Below your usual' : value > high ? 'Above your usual' : 'In your usual range';

/** Why there is no usual range yet: it takes 14 whole days of the last 28. */
export function noUsualWords(days: readonly HealthDay[], measure: Measure) {
	const lately = days.slice(-28);
	const whole = lately.filter((d) => measure.value(d) !== null && !isUnfinished(d, measure)).length;
	const waiting = lately.filter((d) => isUnfinished(d, measure)).length;
	return whole < 14 && whole + waiting >= 14 && waiting > 1
		? 'Your usual range shows once more days have fully arrived.'
		: 'Your usual range shows after 14 days with data in 4 weeks.';
}

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;

/** How many days have no value, and how many haven't fully arrived. Today only counts once it's over. */
export function gaps(
	days: readonly HealthDay[],
	measure: Measure,
	today: string,
	/** The first day there is any data of this kind: what was before it isn't missing. */
	start: string | null = null
) {
	const past = days.filter((day) => day.day !== today && (!start || day.day >= start));
	const waiting = past.filter((day) => isUnfinished(day, measure)).length;
	const missing = past.filter(
		(day) => measure.value(day) === null && !isUnfinished(day, measure)
	).length;
	return { of: past.length, waiting, missing };
}

/** What the gaps in a chart mean. Apple Health writes nothing for a day without exercise. */
export function gapWords(
	{ waiting, missing }: { waiting: number; missing: number },
	kind: DayKind
): string {
	const said: string[] = [];
	if (missing && kind === 'apple_exercise_time')
		said.push(
			`${plural(missing, 'day')} with nothing recorded: either no exercise or no data, Apple Health doesn't say which.`
		);
	else if (missing)
		said.push(`${plural(missing, kind === 'sleep_analysis' ? 'night' : 'day')} without data.`);
	if (waiting)
		said.push(
			`${plural(waiting, 'day')} ${waiting === 1 ? "hasn't" : "haven't"} fully arrived yet, so ${waiting === 1 ? "it isn't" : "they aren't"} compared.`
		);
	return said.join(' ') || 'No days missing.';
}

/** "Apple Watch and iPhone": who recorded a kind in these days. */
export function recordedBy(facts: Pick<HealthFacts, 'recorders'>, kind: DayKind) {
	const names = facts.recorders
		.filter((r) => r.kind === kind)
		.map((r) => r.name ?? 'an unnamed source');
	return names.length > 1
		? `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`
		: (names[0] ?? null);
}

// ---- What the phone is doing ----

export type Notice = { readonly title: string; readonly text: string; readonly steps: string };

const open = 'Open Actually Free Health Data on the iPhone: it sends what is new right away.';

/**
 * History that is still on its way, and kinds that have been quiet for longer than usual. Each has
 * the one step that helps.
 */
export function notices(
	{ received }: Pick<HealthMail, 'received'>,
	words: { day: (at: string) => string; dayTime: (at: string) => string }
): Notice[] {
	const found: Notice[] = [];
	const arriving = received.filter((r) => r.arrivedUpTo);
	if (arriving.length) {
		const upTo = arriving.map(
			(r) => `${healthKinds[r.kind].toLowerCase()} up to ${words.day(r.arrivedUpTo!)}`
		);
		found.push({
			title: 'Older data is still arriving',
			text: `So far: ${upTo.join(', ')}. Later days can look lower than they were, so they aren't compared yet.`,
			steps: 'Keep Actually Free Health Data open on the iPhone. If it has stopped, tap Sync now.'
		});
	}
	const quiet = received.filter((r) => r.quiet);
	if (!quiet.length) return found;
	const heard = received.map((r) => r.receivedAt).sort();
	const lastHeard = heard.at(-1)!;
	const others = received.some((r) => !r.quiet && quiet.every((q) => r.receivedAt > q.receivedAt));
	found.push(
		others
			? {
					title: `No new ${inWords(quiet.map((r) => healthKinds[r.kind]))} for a while`,
					text: `That's longer than usual for you, while other data still arrives. Maybe none was recorded. Last received ${words.dayTime(
						quiet
							.map((r) => r.receivedAt)
							.sort()
							.at(-1)!
					)}.`,
					steps: open
				}
			: {
					title: `Nothing new from your iPhone since ${words.dayTime(lastHeard)}`,
					text: "That's longer than usual for you. iOS decides when the app may send in the background, so nothing has to be wrong, and nothing is lost.",
					steps: open
				}
	);
	return found;
}
