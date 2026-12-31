import { redirect } from '@sveltejs/kit';
import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import {
	activeSession,
	answerChange,
	daySummary,
	readExercise,
	readPlan,
	readToday,
	startSession,
	trainProgress
} from '#lib/server/plan.js';
import { today as todayDate } from '#lib/server/nutrition.js';
import { askNow } from '#lib/fitness/setup.js';
import { workingSets } from '#lib/fitness/sets.js';
import { workoutsNow } from '#lib/fitness/today.js';
import { readSetup } from '#lib/server/setup.js';
import { overrideQuery, readOverrides } from '#lib/fitness/overrides.js';
import type { Actions, PageServerLoad } from './$types.js';

const unavailable = 'Workout service unavailable. Reload to try again.';

export const load: PageServerLoad = async (event) => {
	const { url } = event;
	const chosen = readOverrides(url);
	// An unreachable generator reads as "no workout" (the plan still renders); drift fails.
	const [plan, today, setup, active] = await runLoad(
		event,
		Effect.all(
			[
				readPlan,
				whenAvailable(readToday(chosen)),
				whenAvailable(readSetup),
				whenAvailable(activeSession)
			],
			{ concurrency: 'unbounded' }
		),
		{ unavailable }
	);

	// Without a place there is nothing to plan, so setup starts here.
	if (today?.kind === 'noLocation' || plan.locations.length === 0)
		redirect(303, '/train/setup/place');

	const workout = today?.kind === 'workout' ? today.workout : null;
	// The workout in progress is what this screen is about; the next one waits.
	const shown = active?.workout.exercises ?? workout?.exercises ?? [];
	const [details, summary, progress] = await runLoad(
		event,
		Effect.all(
			[
				Effect.all(
					shown.map((e) => whenAvailable(readExercise(e.exerciseId))),
					{ concurrency: 'unbounded' }
				),
				whenAvailable(daySummary(todayDate())),
				whenAvailable(trainProgress)
			],
			{ concurrency: 'unbounded' }
		)
	);
	const done = summary && workoutsNow(summary, false);
	return {
		plan,
		chosen,
		workout,
		progress,
		ask: setup
			? askNow(
					setup.questions,
					active?.workout.locationId ?? workout?.locationId ?? null,
					new Set(details.flatMap((d) => d?.equipment ?? []))
				)
			: null,
		noExercises: today?.kind === 'noExercises' ? today.message : null,
		// A workout in progress is resumed, not started again.
		active: active
			? {
					id: active.id,
					title: active.workout.title,
					locationId: active.workout.locationId,
					startedAt: active.startedAt,
					loggedAt: active.loggedAt ?? null,
					pausedSec: active.pausedSec,
					live: active.live ?? null,
					moves: active.workout.exercises.map((e, i) => ({
						id: e.exerciseId,
						name: e.name,
						thumbnailUrl: details[i]?.thumbnailUrl ?? null,
						done: workingSets(active.logged.find((l) => l.exerciseId === e.exerciseId)?.sets ?? []),
						sets: e.sets
					}))
				}
			: null,
		now: Date.now(),
		// Sets logged today (null when the summary didn't answer: unknown, not zero).
		setsToday: done ? done.sets : null,
		finishedToday: done ? done.finished.length > 0 : false,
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

const lbPerKg = 1 / 0.45359237;

export const actions: Actions = {
	/** What the owner says about a change: keep it, refuse it, use another weight, or undo that. */
	answer: async (event) => {
		const form = await event.request.formData();
		const said = form.get('answer');
		const answer = said === 'accepted' || said === 'refused' || said === 'instead' ? said : null;
		// The server says so when the weight isn't one.
		const load = Number(
			String(form.get('load') ?? '')
				.trim()
				.replace(',', '.')
		);
		const loadLb = form.get('unit') === 'kg' ? load * lbPerKg : load;
		const program = answerChange({
			key: String(form.get('key') ?? ''),
			answer,
			...(answer === 'instead' ? { loadLb: Number.isFinite(loadLb) ? loadLb : 0 } : {})
		});
		return runAction(event, Effect.as(program, { answered: true, message: null, about: null }), {
			redirectTo: () => `/train${overrideQuery(readOverrides(event.url))}#changes`,
			failure: (problem) => ({
				about: 'change' as const,
				message: Object.values(problem.fields)[0] ?? "Couldn't save that. Try again."
			})
		});
	},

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
				about: 'start' as const,
				message:
					problem.status === 422 || problem.status === 409
						? problem.message
						: "Couldn't start the workout. Try again.",
				errors: {}
			})
		});
	}
};
