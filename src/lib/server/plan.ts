/**
 * Fitness on My Plan: the plan document, today's generated workout, logged sets and the
 * exercise library. The server owns every rule; this module only moves its read models.
 */
import { Effect } from 'effect';
import {
	ActiveSession,
	DaySummary,
	Exercise,
	ExercisePage,
	FinishedSession,
	LocationPreset,
	Plan,
	Session,
	SetHistory,
	StartedSession,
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
export type PlannedExercise = Workout['exercises'][number];
export type Prescription = PlannedExercise['prescription'];
export type ExerciseSummary = (typeof ExercisePage.Type)['items'][number];
export type Exercise = typeof Exercise.Type;
export type ExerciseMedia = Exercise['media'][number];
export type LoggedSet = (typeof SetHistory.Type)['sets'][number];
export type Session = typeof Session.Type;
export type SessionSummary = (typeof FinishedSession.Type)['summary'];
export type DaySummary = typeof DaySummary.Type;

export type SessionEdit =
	| { op: 'swap'; from: string; to: string }
	| { op: 'add'; exerciseId: string; sets?: number }
	| { op: 'remove'; exerciseId: string }
	| { op: 'reorder'; exerciseIds: string[] };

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
}) => send('POST', '/v1/fitness/plan/sessions', input, StartedSession);

/** The unfinished session, or null when there is none. */
export const activeSession = get('/v1/fitness/plan/sessions?active=true', ActiveSession);

/** One session; an unknown id is a 404. */
export const readSession = (id: string) => get(`/v1/fitness/plan/sessions/${segment(id)}`, Session);

export const editSession = (id: string, edit: SessionEdit & { version: number }) =>
	exec('PATCH', `/v1/fitness/plan/sessions/${segment(id)}`, edit);

/** Idempotent: finishing again returns the same summary. */
export const finishSession = (id: string) =>
	send('POST', `/v1/fitness/plan/sessions/${segment(id)}/finish`, undefined, FinishedSession);

/** 204 with no sets logged; 409 once a set is logged. */
export const discardSession = (id: string) =>
	exec('DELETE', `/v1/fitness/plan/sessions/${segment(id)}`);

export const daySummary = (date: string) =>
	get(`/v1/fitness/summary?date=${encodeURIComponent(date)}`, DaySummary);

export type NewSet = {
	requestId: string;
	exerciseId: string;
	reps?: string;
	durationSec?: string;
	loadLb: string;
	/** The owner's own rating, 1 to 10 in half steps; blank when they gave none. */
	rpe: string;
	performedAt?: string;
	workoutSessionId?: string;
};

/** Logs a set as typed; the server parses the numbers (422 with a message). */
export const recordSet = (input: NewSet) => exec('POST', '/v1/fitness/plan/sets', input);
