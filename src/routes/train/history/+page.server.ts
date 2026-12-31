import { Effect, Schema } from 'effect';
import { plusDays } from '#lib/dates.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { decodeRequest } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import {
	readHealthWorkouts,
	removeHealthWorkout,
	restoreHealthWorkout
} from '#lib/server/health.js';
import { today } from '#lib/server/nutrition.js';
import { activeSession, daySummary, readPlan, readSession } from '#lib/server/plan.js';
import type { Actions, PageServerLoad } from './$types.js';

const days = 14;

/**
 * Train · History: finished workouts over the last two weeks, one `/v1/fitness/summary` read per
 * day, and the workouts Apple Health measured. TODO(server): a session list endpoint would
 * replace the per-day reads.
 */
export const load: PageServerLoad = async (event) => {
	event.depends('coach:history');
	// From tomorrow: a workout done further east can be on a day that hasn't begun here.
	const next = plusDays(today(), 1);
	const dates = Array.from({ length: days + 1 }, (_, i) => plusDays(next, -i));
	const [summaries, active, health] = await runLoad(
		event,
		Effect.all(
			[
				Effect.all(
					dates.map((date) => whenAvailable(daySummary(date))),
					{ concurrency: 'unbounded' }
				),
				whenAvailable(activeSession),
				whenAvailable(readHealthWorkouts(plusDays(next, -days), next))
			],
			{ concurrency: 'unbounded' }
		)
	);
	// The workout beside the list: the one asked for, else the newest.
	const sessions = summaries.flatMap((s) => s?.finishedSessions ?? []);
	const asked = event.url.searchParams.get('session');
	const newest = [...sessions].sort(
		(a, b) => Date.parse(b.finishedAt) - Date.parse(a.finishedAt)
	)[0];
	const openId = sessions.some((s) => s.id === asked) ? asked : (newest?.id ?? null);
	const [open, plan] = openId
		? await runLoad(
				event,
				Effect.all([whenAvailable(readSession(openId)), whenAvailable(readPlan)], {
					concurrency: 'unbounded'
				})
			)
		: [null, null];
	return {
		days,
		openId,
		unit: plan?.units ?? 'lb',
		open:
			open?.finishedAt && open.summary
				? {
						id: open.id,
						title: open.workout.title,
						startedAt: open.startedAt,
						finishedAt: open.finishedAt,
						pausedSec: open.pausedSec,
						...(open.loggedAt ? { loggedAt: open.loggedAt } : {}),
						sets: open.summary.sets,
						reps: open.summary.reps,
						volumeLb: open.summary.volumeLb,
						logged: open.logged
					}
				: null,
		/** The one that isn't finished: its sets so far count, on the day it was done. */
		active: active ? { id: active.id, title: active.workout.title } : null,
		going:
			summaries.flatMap((s) => (s?.openSession ? [{ ...s.openSession, date: s.date }] : []))[0] ??
			null,
		// Days whose read failed stay unknown rather than looking like rest days.
		missing: summaries.slice(1).filter((s) => !s).length,
		/** Null when they didn't load. */
		health,
		history: dates
			.map((date, i) => ({
				date,
				known: !!summaries[i],
				sets: summaries[i]?.setsLogged ?? null,
				sessions: summaries[i]?.finishedSessions ?? []
			}))
			.filter((day, i) => i > 0 || day.sessions.length)
	};
};

const IdForm = Schema.Struct({ id: Schema.NonEmptyString });

export const actions: Actions = {
	/** Takes an Apple Health workout out of Train. Apple Health keeps its own copy. */
	removeHealth: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { id } = yield* decodeRequest(IdForm)(event.request);
				yield* removeHealthWorkout(id);
				return { removed: id };
			}),
			{
				redirectTo: () => '/train/history',
				failure: () => ({ message: "Couldn't remove the workout. Try again." })
			}
		),

	restoreHealth: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { id } = yield* decodeRequest(IdForm)(event.request);
				yield* restoreHealthWorkout(id);
				return { restored: id };
			}),
			{
				redirectTo: () => '/train/history',
				failure: () => ({ message: "Couldn't bring the workout back. Try again." })
			}
		)
};
