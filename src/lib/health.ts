/** What arrived from Apple Health, in words. Unknown measures are said to be unknown, never zero. */

/** Every kind Coach keeps, in the order it lists them, with what each is called. */
export const healthKinds = {
	weight: 'Weight',
	workout: 'Workouts',
	sleep_analysis: 'Sleep',
	heart_rate: 'Heart rate',
	resting_heart_rate: 'Resting heart rate',
	heart_rate_variability: 'Heart rate variability',
	step_count: 'Steps',
	active_energy: 'Active energy',
	apple_exercise_time: 'Exercise minutes'
} as const;

export type HealthKind = keyof typeof healthKinds;
/** The kinds a day's facts are made of. */
export type DayKind = Exclude<HealthKind, 'weight' | 'workout'>;

export type Received = {
	readonly kind: HealthKind;
	readonly receivedAt: string;
	/** The paired device's name when it sent this. */
	readonly sender: string | null;
	/** What the phone was told. */
	readonly answer: string;
	readonly problem: string | null;
	readonly problemAt: string | null;
	/** When the oldest and the newest that is here now was measured or started. */
	readonly oldestAt: string | null;
	readonly newestAt: string | null;
	/** Some of it came before Coach kept this kind, and hasn't come again. */
	readonly sendAgain: boolean;
	/** While the phone sends years of history, oldest first: how far it has come. */
	readonly arrivedUpTo: string | null;
	/** Nothing has come for longer than usual for this kind. */
	readonly quiet: boolean;
};

/** Everything Settings › Apple Health shows of what arrived. */
export type HealthMail = {
	readonly received: readonly Received[];
	readonly test: { readonly receivedAt: string; readonly sender: string | null } | null;
	readonly later: readonly { readonly kind: string; readonly receivedAt: string }[];
};

export type Night = {
	readonly fellAsleepAt: string;
	readonly wokeAt: string;
	readonly asleepMin: number;
	readonly stages: {
		readonly coreMin: number;
		readonly deepMin: number;
		readonly remMin: number;
		readonly awakeMin: number;
	} | null;
	readonly napMin: number;
};

/** What was measured on one day. Null is never zero: nothing was recorded. */
export type HealthDay = {
	readonly day: string;
	readonly partial: boolean;
	readonly sleep: Night | null;
	readonly restingBpm: number | null;
	readonly hrvMs: number | null;
	readonly steps: number | null;
	readonly activeKcal: number | null;
	readonly exerciseMin: number | null;
	readonly heartRate: {
		readonly lowest: number;
		readonly average: number;
		readonly highest: number;
	} | null;
	/** Kinds of which more may come: it is today, or the phone hasn't sent all of that day yet. */
	readonly unfinished: readonly DayKind[];
};

/** The middle half of the owner's own last four weeks. */
export type UsualRange = {
	readonly low: number;
	readonly middle: number;
	readonly high: number;
	readonly days: number;
};
export type UsualMeasure =
	| 'asleepMin'
	| 'restingBpm'
	| 'hrvMs'
	| 'steps'
	| 'activeKcal'
	| 'exerciseMin';

export type HealthFacts = {
	readonly days: readonly HealthDay[];
	readonly usual: Readonly<Record<UsualMeasure, UsualRange | null>>;
	readonly recorders: readonly { readonly kind: DayKind; readonly name: string | null }[];
};

export type HealthNote = {
	readonly id: string;
	readonly kind: 'note' | 'question';
	readonly text: string;
	/** The day it is about. */
	readonly day: string;
};

/** A workout logged in Train, until its last set. */
export type LoggedSession = {
	readonly id: string;
	readonly title: string;
	readonly startedAt: string;
	readonly endedAt: string;
};

export type HealthWorkout = {
	readonly id: string;
	readonly activity: string;
	readonly startedAt: string;
	readonly endedAt: string;
	readonly activeKcal: number | null;
	readonly avgBpm: number | null;
	readonly maxBpm: number | null;
	readonly distanceM: number | null;
	readonly sourceName: string | null;
	/** The Train session that covers the same time: one workout, recorded twice. */
	readonly sessionId: string | null;
};

const weekMs = 7 * 86_400_000;
const thisWeek = (at: string, now: number) => now - Date.parse(at) < weekMs;

/** A problem shows for a week: the app doesn't send what was refused a second time. */
export const latestProblem = ({ problem, problemAt }: Received, now: number) =>
	problem && problemAt && thisWeek(problemAt, now) ? { text: problem, at: problemAt } : null;

/** "heart rate, steps and sleep" */
export function inWords(names: readonly string[]) {
	const all = names.map((name) => name.toLowerCase());
	return all.length > 1 ? `${all.slice(0, -1).join(', ')} and ${all.at(-1)}` : (all[0] ?? '');
}

/** "141 bpm average, 176 highest", with what is known of the two. */
function heartRate({ avgBpm, maxBpm }: Pick<HealthWorkout, 'avgBpm' | 'maxBpm'>) {
	if (avgBpm === null) return maxBpm === null ? 'heart rate unknown' : `${maxBpm} bpm highest`;
	return `${avgBpm} bpm average${maxBpm === null ? '' : `, ${maxBpm} highest`}`;
}

const miles = (metres: number) => (metres / 1609.344).toFixed(metres < 16_093 ? 2 : 1);

/** "7 h 12 min" */
export function duration(total: number) {
	if (total < 60) return `${total} min`;
	return total % 60 ? `${Math.floor(total / 60)} h ${total % 60} min` : `${total / 60} h`;
}

export const lengthMin = (span: {
	readonly startedAt: string;
	readonly endedAt: string;
	readonly pausedSec?: number;
}) =>
	Math.round(
		(Date.parse(span.endedAt) - Date.parse(span.startedAt) - (span.pausedSec ?? 0) * 1000) / 60_000
	);

export function minutes(workout: Pick<HealthWorkout, 'startedAt' | 'endedAt'>) {
	const total = lengthMin(workout);
	return total < 1 ? 'under 1 min' : duration(total);
}

/** "45 min · 2.10 mi · 212 kcal · heart rate unknown". Few activities have a distance. */
export const measures = (workout: HealthWorkout) =>
	[
		minutes(workout),
		workout.distanceM === null ? null : `${miles(workout.distanceM)} mi`,
		workout.activeKcal === null ? 'energy unknown' : `${workout.activeKcal} active kcal`,
		heartRate(workout)
	]
		.filter(Boolean)
		.join(' · ');

/** Which session each workout belongs with; the rest stand on their own. */
export function besideSessions(
	workouts: readonly HealthWorkout[],
	sessions: readonly { readonly id: string }[]
) {
	const shown = new Set(sessions.map((session) => session.id));
	const withSession = new Map<string, HealthWorkout[]>();
	const alone: HealthWorkout[] = [];
	for (const workout of workouts) {
		if (!workout.sessionId || !shown.has(workout.sessionId)) alone.push(workout);
		else
			withSession.set(workout.sessionId, [...(withSession.get(workout.sessionId) ?? []), workout]);
	}
	return { withSession, alone };
}
