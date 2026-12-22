import { fail, redirect } from '@sveltejs/kit';
import { Effect } from 'effect';
import { toLb } from '#lib/fitness/units.js';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { isNotFound, whenAvailable } from '#lib/server/effect/errors.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import {
	isActionFailure,
	runAction,
	runLoad,
	type ActionProblem
} from '#lib/server/effect/sveltekit.js';
import {
	activeSession,
	discardSession,
	editSession,
	finishSession,
	listExercises,
	readExercise,
	readPlan,
	readSession,
	setHistory,
	type SessionEdit
} from '#lib/server/plan.js';
import type { Actions, PageServerLoad } from './$types.js';

const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const exerciseIdPattern = /^[a-z0-9_-]{1,120}$/i;

/** A typed number field: blank is left out; anything else is passed on as a number (or NaN, which the action schema refuses). */
const number = (key: string, raw: string) => {
	const text = raw.trim().replace(',', '.');
	return text === '' ? {} : { [key]: Number(text) };
};
const count = (key: 'reps' | 'durationSec', form: FormData) =>
	number(key, String(form.get(key) ?? ''));

/**
 * Active Workout reads a pinned session (`/v1/fitness/plan/sessions/{id}`): the exercises were
 * fixed when it started, so reloads and logged sets never reshuffle it. Without `?session`
 * it resumes the session in progress, or goes back to Fitness to start one.
 */
const unavailable = 'Workout service unavailable. Reload to try again.';

export const load: PageServerLoad = async (event) => {
	const { url } = event;
	event.depends('coach:workout');
	const id = url.searchParams.get('session');
	if (!id || !uuid.test(id)) {
		const active = await runLoad(event, activeSession, { unavailable });
		redirect(303, active ? `/train/workout?session=${active.id}` : '/train');
	}
	// An unknown session (404) goes back to Train; anything else unreachable is a 503.
	const [plan, session] = await runLoad(
		event,
		Effect.all(
			[readPlan, readSession(id).pipe(Effect.catchIf(isNotFound, () => Effect.succeed(null)))],
			{ concurrency: 'unbounded' }
		),
		{ unavailable }
	);
	if (!session) redirect(303, '/train');

	const picker = url.searchParams.get('picker');
	const selected = url.searchParams.get('exercise');
	const extra = url.searchParams.get('extra');
	const swap = session.workout.exercises.find((e) => e.exerciseId === picker);
	const query = url.searchParams.get('q')?.trim() ?? '';
	const searchParams = new URLSearchParams({ limit: '30' });
	if (query) searchParams.set('q', query);
	const muscle = swap?.primaryAreas[0];
	if (muscle && !query) searchParams.set('muscle', muscle);
	const picks = !session.finishedAt && (picker === 'add' || !!swap);
	const [matches, details] = await runLoad(
		event,
		Effect.all(
			[
				picks ? whenAvailable(listExercises(searchParams)) : Effect.succeed(undefined),
				Effect.all(
					(session.finishedAt ? [] : session.workout.exercises).map((planned) =>
						Effect.all(
							[
								whenAvailable(readExercise(planned.exerciseId)),
								whenAvailable(setHistory(planned.exerciseId))
							],
							{
								concurrency: 'unbounded'
							}
						)
					),
					{ concurrency: 'unbounded' }
				)
			],
			{ concurrency: 'unbounded' }
		)
	);
	const picking = matches === undefined ? null : { swap, query, results: matches?.items ?? null };

	const exercises = (session.finishedAt ? [] : session.workout.exercises).map((planned, i) => {
		const [detail, history] = details[i];
		const sets = history ?? [];
		const logged = session.logged.find((l) => l.exerciseId === planned.exerciseId)?.sets ?? [];
		// "Previous" is the most recent earlier session, in the order it was done. Sets logged
		// before sessions existed group by day.
		const key = (s: (typeof sets)[number]) => s.workoutSessionId ?? s.performedAt.slice(0, 10);
		const last = sets.find((s) => s.workoutSessionId !== session.id);
		const previous = last
			? sets.filter((s) => s.workoutSessionId !== session.id && key(s) === key(last)).reverse()
			: [];
		return {
			planned,
			guide: detail
				? {
						media: detail.media,
						thumbnailUrl: detail.thumbnailUrl,
						instructions: detail.instructions,
						primaryAreas: detail.primaryAreas,
						secondaryAreas: detail.secondaryAreas,
						source: detail.source
					}
				: null,
			logged,
			previous,
			requestIds: Array.from({ length: Math.max(planned.sets, logged.length) + 1 }, () =>
				crypto.randomUUID()
			)
		};
	});

	return { plan, session, exercises, picking, selected, extra };
};

/** Back to the workout, at an exercise when there is one (the no-JavaScript path). */
function back(request: Request, session: string, exerciseId?: string) {
	if (request.headers.has('x-sveltekit-action')) return;
	redirect(
		303,
		`/train/workout?session=${session}${exerciseId ? `&ex=${encodeURIComponent(exerciseId)}` : ''}`
	);
}

function sessionFrom(form: FormData) {
	const session = String(form.get('workoutSessionId') ?? '');
	return uuid.test(session) ? session : null;
}

/** The server's first field message, else its message, for 422/409; otherwise the fallback. */
const workoutError = (problem: ActionProblem, fallback: string) =>
	problem.status === 422 || problem.status === 409
		? (Object.values(problem.fields)[0] ?? problem.message)
		: fallback;

export const actions: Actions = {
	log: async (event) => {
		const { request } = event;
		const form = await request.formData();
		const exerciseId = String(form.get('exerciseId') ?? '');
		const session = sessionFrom(form);
		if (!exerciseIdPattern.test(exerciseId) || !session)
			return fail(422, { message: 'Reload and try again.' });
		const result = await runAction(
			event,
			// Through the action layer (the same log_training_set voice and agents use). Blank stays
			// unknown: the API answers which number is missing.
			invokeAction(
				'log_training_set',
				{
					exerciseId,
					...count(form.has('durationSec') ? 'durationSec' : 'reps', form),
					...number(
						'loadLb',
						toLb(String(form.get('load') ?? ''), form.get('loadUnit') === 'kg' ? 'kg' : 'lb')
					),
					...number('rpe', String(form.get('rpe') ?? '')),
					workoutSessionId: session,
					...requestIdOf(form)
				},
				{ context: owner }
			),
			{
				failure: (problem) => ({
					exerciseId,
					message: workoutError(problem, "Couldn't log set. Try again.")
				})
			}
		);
		if (isActionFailure(result)) return result;
		back(request, session, exerciseId);
		return { logged: true };
	},

	/** Swap, add or remove one exercise in the pinned session. */
	edit: async (event) => {
		const { request } = event;
		const form = await request.formData();
		const session = sessionFrom(form);
		const version = Number(form.get('version'));
		const op = String(form.get('op') ?? '');
		const id = (name: string) => {
			const value = String(form.get(name) ?? '');
			return exerciseIdPattern.test(value) ? value : null;
		};
		const from = id('from');
		const to = id('to');
		const exerciseId = id('exerciseId');
		const edit: SessionEdit | null =
			op === 'swap' && from && to
				? { op, from, to }
				: op === 'add' && exerciseId
					? { op, exerciseId }
					: op === 'remove' && exerciseId
						? { op, exerciseId }
						: null;
		if (!session || !edit || !Number.isInteger(version))
			return fail(422, { message: 'Reload and try again.' });
		const result = await runAction(event, editSession(session, { ...edit, version }), {
			failure: (problem) => ({
				message: workoutError(problem, "Couldn't change the workout. Try again.")
			})
		});
		if (isActionFailure(result)) return result;
		back(
			request,
			session,
			edit.op === 'remove' ? undefined : edit.op === 'swap' ? edit.to : edit.exerciseId
		);
		return { edited: true };
	},

	finish: async (event) => {
		const session = sessionFrom(await event.request.formData());
		if (!session) return fail(422, { message: 'Reload and try again.' });
		return runAction(event, Effect.asVoid(finishSession(session)), {
			redirectTo: () => `/train/workout?session=${session}`,
			redirectEnhanced: true,
			failure: () => ({ message: "Couldn't finish the workout. Try again." })
		});
	},

	/** Only a session with no sets can be discarded; the API answers 409 otherwise. */
	discard: async (event) => {
		const session = sessionFrom(await event.request.formData());
		if (!session) return fail(422, { message: 'Reload and try again.' });
		// Already gone (404) counts as discarded.
		const program = discardSession(session).pipe(Effect.catchIf(isNotFound, () => Effect.void));
		return runAction(event, program, {
			redirectTo: () => '/train',
			redirectEnhanced: true,
			failure: (problem) => ({
				message:
					problem.status === 409 ? problem.message : "Couldn't discard the workout. Try again."
			})
		});
	}
};
