/**
 * The numbers on the page for a doctor's visit. Middle values (medians) and ranges of what was
 * measured, always with how many days they are from. Days that are still arriving are left out.
 */
import { isoDay, plusDays } from '#lib/dates.js';
import {
	besideSessions,
	lengthMin,
	type HealthDay,
	type HealthWorkout,
	type LoggedSession
} from '#lib/health.js';
import { isUnfinished, type Measure } from './measures.js';

export type Weighed = {
	readonly at: string;
	readonly lb: number;
	/** Null: typed into Personal Coach. */
	readonly from: string | null;
};

export type Workout = {
	readonly id: string;
	readonly name: string;
	readonly startedAt: string;
	readonly minutes: number;
	readonly avgBpm: number | null;
	readonly maxBpm: number | null;
	readonly from: string;
};

export function median(values: readonly number[]) {
	if (!values.length) return null;
	const sorted = [...values].sort((a, b) => a - b);
	const half = sorted.length >> 1;
	return sorted.length % 2 ? sorted[half] : (sorted[half - 1] + sorted[half]) / 2;
}

/** The longest run of days with nothing recorded, when it is more than one day. */
function longestGap(days: readonly HealthDay[], measure: Measure) {
	let best: { from: string; to: string; days: number } | null = null;
	let run: string[] = [];
	for (const day of days) {
		if (measure.value(day) === null && !isUnfinished(day, measure)) run.push(day.day);
		else run = [];
		if (run.length > Math.max(best?.days ?? 1, 1))
			best = { from: run[0], to: run.at(-1)!, days: run.length };
	}
	return best;
}

export function summary(days: readonly HealthDay[], measure: Measure) {
	const known = days.flatMap((day) => {
		const value = measure.value(day);
		return value === null || isUnfinished(day, measure) ? [] : [{ day, value }];
	});
	const values = known.map((k) => k.value);
	const spans = known.flatMap(({ day }) =>
		measure.chart === 'spans' && day.heartRate ? [day.heartRate] : []
	);
	return {
		/** Days with a value, of all days. */
		days: known.length,
		of: days.length,
		middle: median(values),
		lowest: known.length ? Math.min(...values, ...spans.map((s) => s.lowest)) : null,
		highest: known.length ? Math.max(...values, ...spans.map((s) => s.highest)) : null,
		waiting: days.filter((day) => isUnfinished(day, measure)).length,
		gap: longestGap(days, measure)
	};
}

/** Every workout once: a Train session takes on what the Watch measured during it. */
export function allWorkouts(
	workouts: readonly HealthWorkout[],
	sessions: readonly LoggedSession[]
): Workout[] {
	const { withSession, alone } = besideSessions(workouts, sessions);
	return [
		...sessions.map((session) => {
			const measured = withSession.get(session.id) ?? [];
			const device = measured.find((w) => w.avgBpm !== null || w.maxBpm !== null) ?? measured[0];
			return {
				id: session.id,
				name: session.title,
				startedAt: session.startedAt,
				minutes: Math.max(lengthMin(session), ...measured.map(lengthMin)),
				avgBpm: device?.avgBpm ?? null,
				maxBpm: device?.maxBpm ?? null,
				from: device
					? `Personal Coach and ${device.sourceName ?? 'Apple Health'}`
					: 'Personal Coach'
			};
		}),
		...alone.map((workout) => ({
			id: workout.id,
			name: workout.activity,
			startedAt: workout.startedAt,
			minutes: lengthMin(workout),
			avgBpm: workout.avgBpm,
			maxBpm: workout.maxBpm,
			from: workout.sourceName ?? 'Apple Health'
		}))
	].sort((a, b) => Date.parse(b.startedAt) - Date.parse(a.startedAt));
}

/** "Running", 12 times, 6 h in all. The most frequent first. */
export function byName(workouts: readonly Workout[]) {
	const names = new Map<string, Workout[]>();
	for (const workout of workouts)
		names.set(workout.name, [...(names.get(workout.name) ?? []), workout]);
	return [...names]
		.map(([name, all]) => {
			const highest = all.flatMap((w) => (w.maxBpm === null ? [] : [w.maxBpm]));
			return {
				name,
				count: all.length,
				minutes: all.reduce((sum, w) => sum + w.minutes, 0),
				middleBpm: median(all.flatMap((w) => (w.avgBpm === null ? [] : [w.avgBpm]))),
				highestBpm: highest.length ? Math.max(...highest) : null
			};
		})
		.sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
}

/** Weeks from Monday, or months when there would be more than half a year of weeks. */
export function stretches(from: string, to: string) {
	const length = (Date.parse(to) - Date.parse(from)) / 86_400_000 + 1;
	const months = length > 190;
	const found: { from: string; to: string }[] = [];
	let start = from;
	while (start <= to) {
		const day = new Date(`${start}T00:00:00Z`);
		const end = months
			? new Date(Date.UTC(day.getUTCFullYear(), day.getUTCMonth() + 1, 0))
					.toISOString()
					.slice(0, 10)
			: plusDays(start, (7 - day.getUTCDay()) % 7);
		found.push({ from: start, to: end < to ? end : to });
		start = plusDays(end, 1);
	}
	return { months, list: found };
}

const within = (at: string, { from, to }: { from: string; to: string }) => {
	const day = isoDay(at);
	return day >= from && day <= to;
};

/** What each week or month was like, the newest first. */
export function overTime(
	range: { from: string; to: string },
	days: readonly HealthDay[],
	weights: readonly Weighed[] | null,
	workouts: readonly Workout[] | null,
	measures: readonly Measure[]
) {
	const { months, list } = stretches(range.from, range.to);
	return {
		months,
		rows: list.reverse().map((stretch) => {
			const mine = days.filter((d) => d.day >= stretch.from && d.day <= stretch.to);
			const weighed = weights?.filter((w) => within(w.at, stretch)) ?? [];
			const trained = workouts?.filter((w) => within(w.startedAt, stretch)) ?? null;
			return {
				...stretch,
				weight: { middle: median(weighed.map((w) => w.lb)), count: weighed.length },
				values: measures.map((measure) => summary(mine, measure)),
				workouts: trained && {
					count: trained.length,
					minutes: trained.reduce((sum, w) => sum + w.minutes, 0)
				}
			};
		})
	};
}
