import { error } from '@sveltejs/kit';
import { Effect, Schema } from 'effect';
import { isCalendarDay, isoDay, plusDays } from '#lib/dates.js';
import { workoutsOf } from '#lib/fitness/today.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { decodeRequest, textField } from '#lib/server/effect/form.js';
import { runAction, runLoad, type ActionProblem } from '#lib/server/effect/sveltekit.js';
import { readWeights } from '#lib/server/body.js';
import { readGoal } from '#lib/server/goals.js';
import { readHealthWorkouts } from '#lib/server/health.js';
import { readDiary } from '#lib/server/nutrition.js';
import { daySummary, skipWorkout, startSession, unskipWorkout } from '#lib/server/plan.js';
import { readWeek } from '#lib/server/schedule.js';
import type { Actions, PageServerLoad, RequestEvent } from './$types.js';

/** Weights and Apple Health workouts of the days gone by, read once for the whole week. */
const readMeasured = (first: string, last: string) =>
	Effect.all([whenAvailable(readWeights()), whenAvailable(readHealthWorkouts(first, last))], {
		concurrency: 'unbounded'
	});

/** What a day gone by has on record: its workouts, also one still open, and its food diary. */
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
				workouts: workoutsOf(summary),
				foods,
				kcal: known ? energy.known : null,
				kcalPartial: known && energy.missing > 0,
				kcalAbout: known && energy.estimated > 0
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
					Object.fromEntries(next.map((date, i) => [date, days[i] ? workoutsOf(days[i]) : []]))
				)
			);
			const asked = {
				/** The day just said to have had no workout, to take back without JavaScript. */
				skipped: event.url.searchParams.get('skipped'),
				/** So that logging a workout twice starts one. */
				requestIds: Object.fromEntries(past.map((date) => [date, crypto.randomUUID()]))
			};
			if (!past.length) return { week, ...asked, logged: {}, trained: yield* summaries };
			const [profile, trained, days, [weights, health]] = yield* Effect.all(
				[
					whenAvailable(readGoal),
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
								...(profile?.goal.foodNumbersOff ? { kcal: null } : {}),
								health: health.filter((w) => w.date === date),
								weightLb:
									weights.entries.find((e) => isoDay(e.measuredAt) === date)?.weightLb ?? null
							}
						: null
				] as const;
			});
			return { week, ...asked, logged: Object.fromEntries(logged), trained };
		}),
		{
			notFound: 'Week not found.',
			unavailable: 'Schedule unavailable. Reload to try again.'
		}
	);
};

// ---- A planned workout that nothing was logged for ----

const DayForm = Schema.Struct({ day: textField });
const LogForm = Schema.Struct({ day: textField, requestId: textField });

const weekOf = (event: RequestEvent, more = '') => {
	const query = new URLSearchParams(more);
	const start = event.url.searchParams.get('start');
	if (start) query.set('start', start);
	return `/week${query.size ? `?${query}` : ''}`;
};
const refused = (problem: ActionProblem, fallback: string) =>
	problem.status === 409 || problem.status === 422
		? (Object.values(problem.fields)[0] ?? problem.message)
		: fallback;

export const actions: Actions = {
	/** Starts the workout of that day, to enter its sets. */
	log: (event) => {
		let day = '';
		return runAction(
			event,
			Effect.gen(function* () {
				const input = yield* decodeRequest(LogForm)(event.request);
				day = input.day;
				return yield* startSession(input);
			}),
			{
				redirectTo: ({ id }) => `/train/workout?session=${id}`,
				redirectEnhanced: true,
				failure: (problem) => {
					const conflict = problem.error._tag === 'CoachConflictError' && problem.error.details;
					return {
						day,
						message: refused(problem, "Couldn't open the workout. Try again."),
						active: conflict ? String(conflict.activeSessionId ?? '') : ''
					};
				}
			}
		);
	},

	skip: (event) => {
		let day = '';
		return runAction(
			event,
			Effect.gen(function* () {
				({ day } = yield* decodeRequest(DayForm)(event.request));
				yield* skipWorkout(day);
				return { skipped: day };
			}),
			{
				redirectTo: () => weekOf(event, `skipped=${day}`),
				failure: (problem) => ({
					day,
					message: refused(problem, "Couldn't save that. Try again."),
					active: ''
				})
			}
		);
	},

	unskip: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { day } = yield* decodeRequest(DayForm)(event.request);
				yield* unskipWorkout(day);
				return { unskipped: day };
			}),
			{
				redirectTo: () => weekOf(event),
				failure: () => ({ day: '', message: "Couldn't undo that. Try again.", active: '' })
			}
		)
};
