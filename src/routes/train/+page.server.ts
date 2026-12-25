import { redirect } from '@sveltejs/kit';
import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import {
	activeSession,
	daySummary,
	readExercise,
	readPlan,
	readToday,
	startSession
} from '#lib/server/plan.js';
import { today as todayDate } from '#lib/server/nutrition.js';
import { askNow } from '#lib/fitness/setup.js';
import { readSetup } from '#lib/server/setup.js';
import { readOverrides } from '#lib/fitness/overrides.js';
import type { Actions, PageServerLoad } from './$types.js';

const unavailable = 'Workout service unavailable. Reload to try again.';

export const load: PageServerLoad = async (event) => {
	const { url } = event;
	const chosen = readOverrides(url);
	// An unreachable generator reads as "no workout" (the plan still renders); drift fails.
	const [plan, today, setup] = await runLoad(
		event,
		Effect.all([readPlan, whenAvailable(readToday(chosen)), whenAvailable(readSetup)], {
			concurrency: 'unbounded'
		}),
		{ unavailable }
	);

	// Without a place there is nothing to plan, so setup starts here.
	if (today?.kind === 'noLocation' || plan.locations.length === 0)
		redirect(303, '/train/setup/place');

	const workout = today?.kind === 'workout' ? today.workout : null;
	const [details, active, summary] = await runLoad(
		event,
		Effect.all(
			[
				Effect.all(
					(workout?.exercises ?? []).map((e) => whenAvailable(readExercise(e.exerciseId))),
					{ concurrency: 'unbounded' }
				),
				whenAvailable(activeSession),
				whenAvailable(daySummary(todayDate()))
			],
			{ concurrency: 'unbounded' }
		)
	);
	return {
		plan,
		chosen,
		workout,
		ask: setup
			? askNow(
					setup.questions,
					workout?.locationId ?? null,
					new Set(details.flatMap((d) => d?.equipment ?? []))
				)
			: null,
		noExercises: today?.kind === 'noExercises' ? today.message : null,
		// A workout in progress is resumed, not started again.
		active: active ? { id: active.id, title: active.workout.title } : null,
		// Sets logged today (null when the summary didn't answer: unknown, not zero).
		setsToday: summary ? summary.setsLogged : null,
		finishedToday: summary ? summary.finishedSessions.length > 0 : false,
		requestId: crypto.randomUUID(),
		exercises: details.map((d) =>
			d
				? {
						id: d.id,
						thumbnailUrl: d.thumbnailUrl,
						secondaryAreas: d.secondaryAreas,
						equipment: d.equipment,
						clip: d.media.some((m) => m.kind === 'video3d')
					}
				: null
		)
	};
};

export const actions: Actions = {
	/** Start workout: pins today's workout (with the chosen overrides) as a session, then opens it. */
	start: async (event) => {
		const form = await event.request.formData();
		const chosen = readOverrides(form);
		const program = startSession({
			requestId: String(form.get('requestId') ?? '') || crypto.randomUUID(),
			...(chosen.location ? { location: chosen.location } : {}),
			...(chosen.minutes ? { minutes: chosen.minutes } : {}),
			...(chosen.focus ? { focus: chosen.focus } : {})
		}).pipe(
			Effect.map((session) => session.id),
			// One workout at a time: a second Start resumes the one in progress.
			Effect.catchIf(
				(e) => e._tag === 'CoachConflictError' && typeof e.details?.activeSessionId === 'string',
				(e) =>
					Effect.succeed(
						String((e as { details?: { activeSessionId?: unknown } }).details?.activeSessionId)
					)
			)
		);
		return runAction(event, program, {
			redirectTo: (id) => `/train/workout?session=${id}`,
			redirectEnhanced: true,
			failure: (problem) => ({
				message:
					problem.status === 422 || problem.status === 409
						? problem.message
						: "Couldn't start the workout. Try again.",
				errors: {}
			})
		});
	}
};
