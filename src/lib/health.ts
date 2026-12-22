/** What arrived from Apple Health, in words. Unknown measures are said to be unknown, never zero. */

export type Received = {
	readonly kind: 'weight' | 'workout';
	readonly receivedAt: string;
	/** The paired device's name when it sent this. */
	readonly sender: string | null;
	/** What the phone was told. */
	readonly answer: string;
	readonly problem: string | null;
	readonly problemAt: string | null;
	/** How many from Apple Health are here now. */
	readonly kept: number;
	readonly newestAt: string | null;
};

export type HealthWorkout = {
	readonly id: string;
	readonly activity: string;
	readonly startedAt: string;
	readonly endedAt: string;
	readonly activeKcal: number | null;
	readonly avgBpm: number | null;
	readonly distanceM: number | null;
	readonly sourceName: string | null;
	/** The Train session that covers the same time: one workout, recorded twice. */
	readonly sessionId: string | null;
};

/** A shortcut sends workouts one by one, so a run's problem may be a few answers back. */
const runMs = 10 * 60_000;

/** The problem of the latest run, if it had one. */
export const latestProblem = ({ problem, problemAt, receivedAt }: Received) =>
	problem && problemAt && Date.parse(receivedAt) - Date.parse(problemAt) <= runMs ? problem : null;

const miles = (metres: number) => (metres / 1609.344).toFixed(metres < 16_093 ? 2 : 1);

export function minutes(workout: Pick<HealthWorkout, 'startedAt' | 'endedAt'>) {
	const total = Math.round((Date.parse(workout.endedAt) - Date.parse(workout.startedAt)) / 60_000);
	if (total < 1) return 'under 1 min';
	if (total < 60) return `${total} min`;
	return total % 60 ? `${Math.floor(total / 60)} h ${total % 60} min` : `${total / 60} h`;
}

/** "45 min · 2.10 mi · 212 kcal · heart rate unknown". Few activities have a distance. */
export const measures = (workout: HealthWorkout) =>
	[
		minutes(workout),
		workout.distanceM === null ? null : `${miles(workout.distanceM)} mi`,
		workout.activeKcal === null ? 'energy unknown' : `${workout.activeKcal} active kcal`,
		workout.avgBpm === null ? 'heart rate unknown' : `${workout.avgBpm} bpm average`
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
