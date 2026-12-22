import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { activeSession, daySummary } from '#lib/server/plan.js';
import type { PageServerLoad } from './$types.js';

const days = 14;
const isoDay = (d: Date) => new Intl.DateTimeFormat('sv-SE').format(d);

/**
 * Train · History: finished workouts over the last two weeks, one `/v1/fitness/summary` read per
 * day. TODO(server): a session list endpoint would replace the per-day reads.
 */
export const load: PageServerLoad = async (event) => {
	const now = new Date();
	const dates = Array.from({ length: days }, (_, i) =>
		isoDay(new Date(now.getFullYear(), now.getMonth(), now.getDate() - i))
	);
	const [summaries, active] = await runLoad(
		event,
		Effect.all(
			[
				Effect.all(
					dates.map((date) => whenAvailable(daySummary(date))),
					{ concurrency: 'unbounded' }
				),
				whenAvailable(activeSession)
			],
			{ concurrency: 'unbounded' }
		)
	);
	return {
		days,
		active: active ? { id: active.id, title: active.workout.title } : null,
		// Days whose read failed stay unknown rather than looking like rest days.
		missing: summaries.filter((s) => !s).length,
		history: dates.map((date, i) => ({
			date,
			known: !!summaries[i],
			sets: summaries[i]?.setsLogged ?? null,
			sessions: summaries[i]?.finishedSessions ?? []
		}))
	};
};
