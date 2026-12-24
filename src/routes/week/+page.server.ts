import { error } from '@sveltejs/kit';
import { Effect } from 'effect';
import { isCalendarDay, isoDay, plusDays } from '#lib/dates.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { readWeights } from '#lib/server/body.js';
import { readHealthWorkouts } from '#lib/server/health.js';
import { readDiary } from '#lib/server/nutrition.js';
import { daySummary } from '#lib/server/plan.js';
import { readWeek } from '#lib/server/schedule.js';
import type { PageServerLoad } from './$types.js';

/** Weights and Apple Health workouts of the days gone by, read once for the whole week. */
const readMeasured = (first: string, last: string) =>
	Effect.all(
		[
			whenAvailable(readWeights()),
			whenAvailable(readHealthWorkouts(new Date(`${first}T00:00`), new Date(`${last}T23:59:59`)))
		],
		{ concurrency: 'unbounded' }
	);

/** What a day gone by has on record: its finished workouts and its food diary. */
const readDay = (date: string) =>
	Effect.all([whenAvailable(daySummary(date)), whenAvailable(readDiary(date))], {
		concurrency: 'unbounded'
	}).pipe(
		Effect.map(([summary, diary]) => {
			// Without both answers "nothing logged" could be wrong, so the day stays unknown.
			if (!summary || !diary) return null;
			const energy = diary.nutrients.find((n) => n.unit === 'kcal');
			const foods = diary.entries.length;
			const known = energy !== undefined && energy.missing < foods;
			return {
				workouts: summary.finishedSessions,
				foods,
				kcal: known ? energy.known : null,
				kcalPartial: known && energy.missing > 0
			};
		})
	);

export const load: PageServerLoad = async (event) => {
	event.depends('coach:agenda');
	const start = event.url.searchParams.get('start');
	if (start !== null && !isCalendarDay(start)) error(404, 'There is no such week.');
	return runLoad(
		event,
		Effect.gen(function* () {
			const week = yield* readWeek(start);
			const past = week.days.filter((day) => day.date < week.today).map((day) => day.date);
			// Today, and tomorrow for a workout done further east, where that day has begun.
			const next = week.days
				.map((day) => day.date)
				.filter((date) => date === week.today || date === plusDays(week.today, 1));
			const summaries = Effect.all(
				next.map((date) => whenAvailable(daySummary(date))),
				{ concurrency: 'unbounded' }
			).pipe(
				Effect.map((days) =>
					Object.fromEntries(next.map((date, i) => [date, days[i]?.finishedSessions ?? []]))
				)
			);
			if (!past.length) return { week, logged: {}, trained: yield* summaries };
			const [trained, days, [weights, health]] = yield* Effect.all(
				[
					summaries,
					Effect.all(past.map(readDay), { concurrency: 'unbounded' }),
					readMeasured(past[0], past[past.length - 1])
				],
				{ concurrency: 'unbounded' }
			);
			const logged = past.map((date, i) => {
				const day = days[i];
				return [
					date,
					day && weights && health
						? {
								...day,
								health: health.filter((w) => isoDay(w.startedAt) === date),
								weightLb:
									weights.entries.find((e) => isoDay(e.measuredAt) === date)?.weightLb ?? null
							}
						: null
				] as const;
			});
			return { week, logged: Object.fromEntries(logged), trained };
		}),
		{
			notFound: 'Week not found.',
			unavailable: 'Schedule unavailable. Reload to try again.'
		}
	);
};
