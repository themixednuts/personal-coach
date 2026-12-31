/**
 * Fitness on My Plan: the plan document, today's generated workout, logged sets and the
 * exercise library. The server owns every rule; this module only moves its read models.
 */
import { Effect } from 'effect';
import {
	ActiveSession,
	DaySummary,
	Exercise,
	ExerciseChoices,
	ExercisePage,
	FinishedSession,
	GearCorrected,
	GearLogged,
	Live,
	LocationPreset,
	Plan,
	PlanBasis,
	Session,
	SetHistory,
	SetResult,
	StartedSession,
	TrainProgress,
	Workout
} from './contracts/train.js';
import { exec, get, segment, send } from './effect/http.js';

export type Plan = typeof Plan.Type;
export type Location = Plan['locations'][number];
export type DayType = Workout['dayType'];
export type Goal = Plan['goal'];
export type Experience = NonNullable<Plan['experience']>;
export type SplitMode = Plan['splitMode'];
export type Region = Plan['limitations'][number]['region'];
export type Workout = typeof Workout.Type;
export type PlanChange = Workout['changes'][number];
export type PlanBasis = typeof PlanBasis.Type;
export type TrainProgress = typeof TrainProgress.Type;
export type PlannedExercise = Workout['exercises'][number];
export type Prescription = PlannedExercise['prescription'];
export type ExerciseSummary = (typeof ExercisePage.Type)['items'][number];
export type Exercise = typeof Exercise.Type;
export type ExerciseMedia = Exercise['media'][number];
export type LoggedSet = (typeof SetHistory.Type)['sets'][number];
export type Session = typeof Session.Type;
export type Live = typeof Live.Type;
export type GearLogged = typeof GearLogged.Type;
export type SessionSummary = (typeof FinishedSession.Type)['summary'];
export type DaySummary = typeof DaySummary.Type;

export type SessionEdit =
	| { op: 'swap'; from: string; to: string }
	| { op: 'add'; exerciseId: string; sets?: number }
	| { op: 'remove'; exerciseId: string }
	| { op: 'reorder'; exerciseIds: string[] }
	/** Done back to back, resting after the last. */
	| { op: 'superset'; exerciseIds: string[] }
	| { op: 'separate'; exerciseId: string }
	/** Only the lowering part, or whole ones again. */
	| { op: 'lowering'; exerciseId: string; on: boolean };

/** Image URLs point at the API; the browser loads them through our proxy route. */
const proxied = (url: string | null) =>
	url?.startsWith('/v1/fitness/exercises/') ? url.replace('/v1/fitness', '/train') : url;

export const readPlan = get('/v1/fitness/plan', Plan);

/** Saves the whole plan; a stale `version` is a 409, invalid fields a 422 with field errors. */
export const savePlan = (plan: Plan) => exec('PUT', '/v1/fitness/plan', plan);

export const locationPreset = (preset: 'commercialGym' | 'homeGym' | 'bodyweight') =>
	send('POST', `/v1/fitness/plan/locations/presets/${preset}`, undefined, LocationPreset);

export type TodayResult =
	| { kind: 'workout'; workout: Workout }
	| { kind: 'noLocation' }
	/** Nothing fits the focus and gear; the server's message says what to change. */
	| { kind: 'noExercises'; message: string };

/** Today's workout: 409 means no place yet, a `noExercises` 422 means nothing fits. */
export function readToday(options: {
	location?: string | null;
	minutes?: number | null;
	focus?: string | null;
}) {
	const query = new URLSearchParams();
	if (options.location) query.set('location', options.location);
	if (options.minutes) query.set('minutes', String(options.minutes));
	if (options.focus) query.set('focus', options.focus);
	return get(`/v1/fitness/plan/today?${query}`, Workout).pipe(
		Effect.map((workout): TodayResult => ({ kind: 'workout', workout })),
		Effect.catchTag('CoachConflictError', () =>
			Effect.succeed<TodayResult>({ kind: 'noLocation' })
		),
		Effect.catchIf(
			(e) => e._tag === 'CoachValidationError' && e.code === 'noExercises',
			(e) =>
				Effect.succeed<TodayResult>({
					kind: 'noExercises',
					message: e.message || 'No exercises fit.'
				})
		)
	);
}

export const planBasis = get('/v1/fitness/plan/basis', PlanBasis);

export const trainProgress = get('/v1/fitness/plan/progress', TrainProgress);

/** What the owner says about a change; null takes it back. */
export const answerChange = (input: {
	key: string;
	answer: 'accepted' | 'refused' | 'instead' | null;
	loadLb?: number;
}) => exec('PUT', '/v1/fitness/plan/answers', input);

export const listExercises = (query: URLSearchParams) =>
	get(`/v1/fitness/exercises?${query}`, ExercisePage).pipe(
		Effect.map((page) => ({
			...page,
			items: page.items.map((e) => ({ ...e, thumbnailUrl: proxied(e.thumbnailUrl) }))
		}))
	);

/** One exercise; an unknown id is a 404. */
export const readExercise = (id: string) =>
	get(`/v1/fitness/exercises/${segment(id)}`, Exercise).pipe(
		Effect.map((e): Exercise => ({
			...e,
			thumbnailUrl: proxied(e.thumbnailUrl),
			media: e.media.map((m) => ({ ...m, url: proxied(m.url) ?? m.url }))
		}))
	);

/** Logged sets for one exercise, newest first. */
export const setHistory = (exerciseId: string) =>
	get(`/v1/fitness/plan/sets?exerciseId=${encodeURIComponent(exerciseId)}`, SetHistory).pipe(
		Effect.map((body) => body.sets)
	);

// ---- Pinned sessions: a started workout is stored, so it never reshuffles mid-session ----

/** Pins today's workout. A second start is a 409 whose `details.activeSessionId` is the running one. */
export const startSession = (input: {
	requestId: string;
	location?: string;
	minutes?: number;
	focus?: string;
	/** A day gone by that it was done on, to log it now. */
	day?: string;
}) => send('POST', '/v1/fitness/plan/sessions', input, StartedSession);

const skipPath = (day: string) => `/v1/fitness/plan/skipped/${segment(day)}`;

/** The workout planned for a day gone by didn't happen. */
export const skipWorkout = (day: string) => exec('PUT', skipPath(day));

export const unskipWorkout = (day: string) => exec('DELETE', skipPath(day));

/** The unfinished session, or null when there is none. */
export const activeSession = get('/v1/fitness/plan/sessions?active=true', ActiveSession);

/** One session; an unknown id is a 404. */
export const readSession = (id: string) => get(`/v1/fitness/plan/sessions/${segment(id)}`, Session);

/** What can be added to a workout, or take an exercise's place. */
export const sessionChoices = (
	id: string,
	options: { q?: string; instead?: string; otherGear?: boolean }
) => {
	const query = new URLSearchParams();
	if (options.q) query.set('q', options.q);
	if (options.instead) query.set('instead', options.instead);
	if (options.otherGear) query.set('otherGear', 'true');
	return get(`/v1/fitness/plan/sessions/${segment(id)}/choices?${query}`, ExerciseChoices).pipe(
		Effect.map((found) => ({
			...found,
			items: found.items.map((e) => ({ ...e, thumbnailUrl: proxied(e.thumbnailUrl) }))
		}))
	);
};

export const editSession = (id: string, edit: SessionEdit & { version: number }) =>
	exec('PATCH', `/v1/fitness/plan/sessions/${segment(id)}`, edit);

const inSession = (id: string, what: string) => `/v1/fitness/plan/sessions/${segment(id)}/${what}`;

/** Idempotent: finishing again returns the same summary. */
export const finishSession = (id: string) =>
	send('POST', inSession(id, 'finish'), undefined, FinishedSession);

export const pauseSession = (id: string) =>
	send('POST', inSession(id, 'pause'), undefined, Session);

/** Ends a pause. Logging a set does too. */
export const goOn = (id: string) => send('POST', inSession(id, 'go-on'), undefined, Session);

/** The owner is doing something in the workout, so it doesn't pause by itself yet. */
export const touchSession = (id: string) =>
	send('POST', inSession(id, 'touch'), undefined, Session);

/** As long as this exercise rests, else the last one that was logged. */
export const startRest = (id: string, exerciseId?: string) =>
	send('POST', inSession(id, 'rest'), exerciseId ? { exerciseId } : {}, Session);

/** The owner is ready for the next set: only that ends a rest, or logging it. */
export const endRest = (id: string) => send('DELETE', inSession(id, 'rest'), undefined, Session);

/** How long to rest is suggested, now and after the sets of this exercise still to come. */
export const changeRest = (id: string, seconds: number) =>
	send('PUT', inSession(id, 'rest'), { seconds }, Session);

/** Back in progress; 409 while another workout is. */
export const reopenSession = (id: string) =>
	send('POST', `/v1/fitness/plan/sessions/${segment(id)}/reopen`, undefined, Session);

/** Removes a workout with its sets. One without any is really gone, the rest can be restored. */
export const removeSession = (id: string) =>
	exec('DELETE', `/v1/fitness/plan/sessions/${segment(id)}`);

export const restoreSession = (id: string) =>
	send('POST', `/v1/fitness/plan/sessions/${segment(id)}/restore`, undefined, Session);

export const daySummary = (date: string) =>
	get(`/v1/fitness/summary?date=${encodeURIComponent(date)}`, DaySummary);

/** What was done in a set, as typed: the server parses the numbers (422 with a message). */
export type SetFields = {
	reps?: string;
	durationSec?: string;
	/** One of these, or neither for bodyweight. Kilograms are kept as typed. */
	loadLb?: string;
	loadKg?: string;
	loadMode?: 'added' | 'assisted';
	kind?: 'work' | 'warmup';
	side?: 'left' | 'right';
	/** The owner's own rating, 1 to 10 in half steps; blank when they gave none. */
	rpe: string;
};

export type NewSet = SetFields & {
	requestId: string;
	exerciseId: string;
	performedAt?: string;
	workoutSessionId?: string;
	/** Sets of the exercise the page showed in the workout: 409 `loggedElsewhere` when it's others. */
	loggedBefore?: number;
};

export type RoundSet = Omit<NewSet, 'workoutSessionId'>;

/** Logs sets of a workout at once: all of them or none. Sent again, it adds nothing. */
export const recordRound = (id: string, sets: readonly RoundSet[]) =>
	send('POST', inSession(id, 'sets'), { sets }, Session);

/** Takes back what was just logged, with the rest after it. */
export const undoRound = (id: string, sets: readonly string[]) =>
	send('POST', inSession(id, 'undo'), { sets }, Session);

/** Logs a set outside a workout, or in one by `workoutSessionId`. */
export const recordSet = (input: NewSet) => exec('POST', '/v1/fitness/plan/sets', input);

const setPath = (id: string, suffix = '') => `/v1/fitness/plan/sets/${segment(id)}${suffix}`;

/** Replaces what was logged. A stale version is a 409. */
export const correctSet = (id: string, input: SetFields & { version: number }) =>
	send('PUT', setPath(id), input, SetResult);

export const removeSet = (id: string) => exec('DELETE', setPath(id));

export const restoreSet = (id: string) => exec('POST', setPath(id, '/restore'));

/** A weight as it was entered. */
export type Weight = NonNullable<GearLogged['groups'][number]['from']>;

/** The sets logged with a weight that a change of the gear at this place took away, or with none. */
export const gearLogged = (place: string, before: Location['sizes']) =>
	send('POST', '/v1/fitness/plan/gear/logged', { place, before }, GearLogged);

/** Gives sets another weight, or none. 409 when one of them changed: then none is. */
export const correctGear = (input: {
	place: string;
	changes: readonly { sets: readonly { id: string; version: number }[]; to: Weight | null }[];
	/** Also plan the workout in progress again with the gear of the place. */
	workout: boolean;
}) => send('POST', '/v1/fitness/plan/gear/correct', input, GearCorrected);
