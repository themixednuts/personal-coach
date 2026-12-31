import { fail, redirect } from '@sveltejs/kit';
import { Effect } from 'effect';
import { isNotFound, whenAvailable } from '#lib/server/effect/errors.js';
import {
	isActionFailure,
	runAction,
	runLoad,
	type ActionProblem
} from '#lib/server/effect/sveltekit.js';
import {
	activeSession,
	changeRest,
	correctSet,
	editSession,
	endRest,
	finishSession,
	goOn,
	pauseSession,
	readExercise,
	readPlan,
	readSession,
	recordRound,
	removeSession,
	removeSet,
	reopenSession,
	restoreSession,
	restoreSet,
	sessionChoices,
	setHistory,
	startRest,
	touchSession,
	undoRound,
	type Session,
	type SessionEdit,
	type SetFields
} from '#lib/server/plan.js';
import { readSupplements, takeable } from '#lib/server/supplements.js';
import type { Actions, PageServerLoad, RequestEvent } from './$types.js';

/** For this long after a workout, a shake is offered with it. */
const afterwards = 3 * 60 * 60 * 1000;

const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const exerciseIdPattern = /^[a-z0-9_-]{1,120}$/i;

/**
 * What was done in a set, as typed: the API parses the numbers and says which one is wrong. The
 * load goes in the unit it was typed in, so kilograms stay exact. A round has each field once for
 * every set, in order; `nth` is the set.
 */
function setFields(form: FormData, nth = 0): SetFields {
	const field = (name: string) => String(form.getAll(name)[nth] ?? '');
	const text = (name: string) => field(name).trim().replace(',', '.');
	const one = <T extends string>(name: string, values: readonly T[]) =>
		values.find((value) => value === field(name));
	const mode = one('loadMode', ['added', 'assisted']);
	const side = one('side', ['left', 'right']);
	// A bodyweight set: whatever stands in the hidden load field doesn't count.
	const load = form.has('loadMode') && field('loadMode') === '' ? '' : text('load');
	return {
		...(field('timed') === 'true' ? { durationSec: text('amount') } : { reps: text('amount') }),
		...(form.get('loadUnit') === 'kg' ? { loadKg: load } : { loadLb: load }),
		...(mode ? { loadMode: mode } : {}),
		kind: one('kind', ['work', 'warmup']) ?? 'work',
		...(side ? { side } : {}),
		rpe: text('rpe')
	};
}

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
	const otherGear = url.searchParams.has('otherGear');
	const picks = !session.finishedAt && (picker === 'add' || !!swap);
	const [matches, details] = await runLoad(
		event,
		Effect.all(
			[
				picks
					? whenAvailable(sessionChoices(id, { q: query, instead: swap?.exerciseId, otherGear }))
					: Effect.succeed(undefined),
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
	const picking = matches === undefined ? null : { swap, query, otherGear, found: matches ?? null };

	const inWorkout = new Set(session.workout.exercises.map((e) => e.exerciseId));
	/** Swapped or taken out after sets of them were logged: the sets stay in the workout. */
	const takenOut = await runLoad(
		event,
		Effect.forEach(
			session.logged.filter((l) => !inWorkout.has(l.exerciseId)),
			(l) =>
				Effect.map(whenAvailable(readExercise(l.exerciseId)), (detail) => ({
					...l,
					primaryAreas: detail?.primaryAreas ?? []
				})),
			{ concurrency: 'unbounded' }
		)
	);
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
						equipment: detail.equipment,
						source: detail.source
					}
				: null,
			logged,
			previous,
			lastDone: last?.performedAt,
			requestIds: Array.from({ length: 2 * planned.sets + 1 }, () => crypto.randomUUID())
		};
	});

	const justNow = !!session.finishedAt && Date.now() - Date.parse(session.finishedAt) < afterwards;
	const taking = justNow ? await runLoad(event, whenAvailable(readSupplements)) : null;

	/** The logged set to correct without JavaScript (`?set=`), or `new` for one more. */
	const asked = url.searchParams.get('set');
	const correcting = session.logged
		.flatMap((l) => l.sets.map((set) => ({ exerciseId: l.exerciseId, name: l.name, set })))
		.find((l) => l.set.id === asked);
	return {
		plan,
		session,
		/** For the timers until the page's own clock runs. */
		now: Date.now(),
		exercises,
		takenOut,
		picking,
		selected,
		extra,
		correcting: correcting ?? null,
		/** It just ended: something to eat is one tap away. */
		justNow,
		shakes: taking ? takeable(taking).items.filter((item) => item.kind === 'shake') : [],
		/** For a set added on the finished workout, so sending the form twice adds one. */
		requestId: crypto.randomUUID()
	};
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

/**
 * The server's first field message, else its message, for 422/409; otherwise the fallback. Without
 * a clear answer it may have been saved, which the page under this message shows.
 */
const workoutError = (problem: ActionProblem, fallback: string) =>
	problem.status === 422 || problem.status === 409
		? (Object.values(problem.fields)[0] ?? problem.message)
		: problem.status >= 500
			? 'Not confirmed: it may be saved already. Check this page before trying again.'
			: fallback;

const isExerciseId = (value: string) => exerciseIdPattern.test(value);
const exerciseFrom = (form: FormData) => {
	const value = String(form.get('exerciseId') ?? '');
	return isExerciseId(value) ? value : undefined;
};

/** How the workout stands after a change, so the page needn't be read again. */
const clockOf = ({ live, pausedSec }: Session) => ({ clock: { live: live ?? null, pausedSec } });

/** Removes a set or brings it back. */
async function changeSet(event: RequestEvent, change: typeof removeSet, fallback: string) {
	const form = await event.request.formData();
	const session = sessionFrom(form);
	const id = String(form.get('id') ?? '');
	if (!session || !uuid.test(id)) return fail(422, { message: 'Reload and try again.' });
	const result = await runAction(event, Effect.as(change(id), { changed: id }), {
		failure: (problem) => ({ message: workoutError(problem, fallback) })
	});
	if (!isActionFailure(result)) back(event.request, session, exerciseFrom(form));
	return result;
}

export const actions: Actions = {
	/**
	 * Logs a set, or a round of a superset: all of its sets or none. A button named `only` logs
	 * just its set, and one named `noWeight` does so with no weight.
	 */
	log: async (event) => {
		const { request } = event;
		const form = await request.formData();
		const session = sessionFrom(form);
		const list = (name: string) => form.getAll(name).map(String);
		const before = list('loggedBefore');
		const noWeight = form.get('noWeight');
		const only = noWeight ?? form.get('only');
		const exercises = list('exerciseId');
		const ids = list('requestId');
		if (!session || !ids.every((id) => uuid.test(id)) || !exercises.every(isExerciseId))
			return fail(422, { message: 'Reload and try again.' });
		const sets = exercises
			.map((exerciseId, nth) => ({
				requestId: ids[nth] ?? crypto.randomUUID(),
				exerciseId,
				...setFields(form, nth),
				...(/^\d{1,3}$/.test(before[nth] ?? '') ? { loggedBefore: Number(before[nth]) } : {})
			}))
			.filter((set) => only === null || set.requestId === only)
			.map((set) => (noWeight === null ? set : { ...set, loadKg: undefined, loadLb: '0' }));
		if (!sets.length) return fail(422, { message: 'Reload and try again.' });
		const result = await runAction(
			event,
			Effect.map(recordRound(session, sets), (saved) => ({
				logged: sets.map((set) => set.requestId),
				...clockOf(saved)
			})),
			{
				failure: (problem) => {
					// Another tab logged it first: the page asks instead of doubling it.
					const elsewhere =
						problem.error._tag === 'CoachConflictError' &&
						problem.error.details?.code === 'loggedElsewhere';
					return {
						elsewhere,
						// Else its answer was lost and the numbers were changed since.
						message:
							problem.status === 409 && !elsewhere
								? 'This was already saved. Check it and correct it if it changed.'
								: workoutError(problem, "Couldn't log it. Try again.")
					};
				}
			}
		);
		if (!isActionFailure(result)) back(request, session, sets[0].exerciseId);
		return result;
	},

	/** Takes back what was just logged together. */
	undo: async (event) => {
		const form = await event.request.formData();
		const session = sessionFrom(form);
		const ids = form.getAll('id').map(String);
		if (!session || !ids.length || !ids.every((id) => uuid.test(id)))
			return fail(422, { message: 'Reload and try again.' });
		return runAction(event, Effect.map(undoRound(session, ids), clockOf), {
			failure: (problem) => ({ message: workoutError(problem, "Couldn't undo it. Try again.") })
		});
	},

	/** The rest and the pause: `change` says what happens to them. */
	clock: async (event) => {
		const { request } = event;
		const form = await request.formData();
		const session = sessionFrom(form);
		const change = String(form.get('change') ?? '');
		const exerciseId = exerciseFrom(form);
		const seconds = Number(form.get('seconds'));
		const changes: Record<string, ReturnType<typeof goOn>> = session
			? {
					pause: pauseSession(session),
					goOn: goOn(session),
					touch: touchSession(session),
					ready: endRest(session),
					rest: startRest(session, exerciseId),
					length: changeRest(session, seconds)
				}
			: {};
		if (!session || !Object.hasOwn(changes, change))
			return fail(422, { message: 'Reload and try again.' });
		const result = await runAction(event, Effect.map(changes[change], clockOf), {
			failure: (problem) => ({
				message: workoutError(problem, "Couldn't change it. Try again.")
			})
		});
		if (!isActionFailure(result)) back(request, session, exerciseId);
		return result;
	},

	/** Corrects a logged set. */
	correct: async (event) => {
		const { request } = event;
		const form = await request.formData();
		const session = sessionFrom(form);
		const id = String(form.get('id') ?? '');
		const version = Number(form.get('version'));
		if (!session || !uuid.test(id) || !Number.isInteger(version))
			return fail(422, { message: 'Reload and try again.' });
		const result = await runAction(
			event,
			Effect.map(correctSet(id, { version, ...setFields(form) }), (set) => ({ corrected: set })),
			{
				failure: (problem) => ({
					message: workoutError(problem, "Couldn't save the set. Try again.")
				})
			}
		);
		if (!isActionFailure(result)) back(request, session, exerciseFrom(form));
		return result;
	},

	removeSet: (event) => changeSet(event, removeSet, "Couldn't remove the set. Try again."),
	restoreSet: (event) => changeSet(event, restoreSet, "Couldn't bring the set back. Try again."),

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
		const edit: Exclude<SessionEdit, { op: 'reorder' }> | null =
			op === 'swap' && from && to
				? { op, from, to }
				: op === 'add' && exerciseId
					? { op, exerciseId }
					: op === 'remove' && exerciseId
						? { op, exerciseId }
						: op === 'superset'
							? { op, exerciseIds: form.getAll('exerciseIds').map(String) }
							: op === 'separate' && exerciseId
								? { op, exerciseId }
								: op === 'lowering' && exerciseId
									? { op, exerciseId, on: form.get('on') === 'true' }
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
			edit.op === 'swap'
				? edit.to
				: edit.op === 'superset'
					? edit.exerciseIds[0]
					: edit.op === 'remove'
						? undefined
						: edit.exerciseId
		);
		return { edited: true };
	},

	finish: async (event) => {
		const session = sessionFrom(await event.request.formData());
		if (!session) return fail(422, { message: 'Reload and try again.' });
		return runAction(event, Effect.as(finishSession(session), { finished: true }), {
			redirectTo: () => `/train/workout?session=${session}`,
			failure: (problem) => ({
				message: workoutError(problem, "Couldn't finish the workout. Try again.")
			})
		});
	},

	/** Back in progress, to log more or change its exercises. */
	reopen: async (event) => {
		const session = sessionFrom(await event.request.formData());
		if (!session) return fail(422, { message: 'Reload and try again.' });
		return runAction(event, Effect.as(reopenSession(session), { reopened: true }), {
			redirectTo: () => `/train/workout?session=${session}`,
			failure: (problem) => ({
				message: workoutError(problem, "Couldn't reopen the workout. Try again.")
			})
		});
	},

	/** Takes the workout out with its sets. One without any is really gone. */
	remove: async (event) => {
		const session = sessionFrom(await event.request.formData());
		if (!session) return fail(422, { message: 'Reload and try again.' });
		// Already gone (404) counts as removed.
		const program = removeSession(session).pipe(Effect.catchIf(isNotFound, () => Effect.void));
		return runAction(event, Effect.as(program, { removed: session }), {
			redirectTo: () => '/train',
			failure: (problem) => ({
				message: workoutError(problem, "Couldn't remove the workout. Try again.")
			})
		});
	},

	restore: async (event) => {
		const session = sessionFrom(await event.request.formData());
		if (!session) return fail(422, { message: 'Reload and try again.' });
		return runAction(event, Effect.as(restoreSession(session), { restored: session }), {
			redirectTo: () => `/train/workout?session=${session}`,
			failure: (problem) => ({
				message: workoutError(problem, "Couldn't bring the workout back. Try again.")
			})
		});
	}
};
