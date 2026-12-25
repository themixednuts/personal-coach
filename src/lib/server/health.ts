/** Apple Health data an iPhone sent to coach-server, and the owner's notes for a doctor. */
import { Effect } from 'effect';
import type {
	HealthFacts,
	HealthMail,
	HealthNote,
	HealthWorkout,
	LoggedSession
} from '#lib/health.js';
import {
	HealthFacts as Facts,
	HealthNotes,
	HealthReceived,
	HealthWorkouts
} from './contracts/health.js';
import { exec, get, segment } from './effect/http.js';

export const readReceived = get('/v1/health/received', HealthReceived).pipe(
	Effect.map((mail): HealthMail => mail)
);

/** What Apple Health measured and what was logged in Train, from `from` until `to`. */
export const readAllWorkouts = (from: Date, to: Date) =>
	get(`/v1/health/workouts?from=${from.toISOString()}&to=${to.toISOString()}`, HealthWorkouts).pipe(
		Effect.map(
			(all): { workouts: readonly HealthWorkout[]; sessions: readonly LoggedSession[] } => all
		)
	);

export const readHealthWorkouts = (from: Date, to: Date) =>
	Effect.map(readAllWorkouts(from, to), ({ workouts }) => workouts);

/** The facts of each day: the latest `days`, or those from one day to another. */
export const readFacts = (which: { days: number } | { from: string; to: string }) =>
	get(
		`/v1/health/facts?${new URLSearchParams(Object.entries(which).map(([k, v]) => [k, String(v)]))}`,
		Facts
	).pipe(Effect.map((facts): HealthFacts => facts));

export const readNotes = get('/v1/health/notes', HealthNotes).pipe(
	Effect.map(({ notes }): readonly HealthNote[] => notes)
);

export const addNote = (note: {
	requestId: string;
	kind: HealthNote['kind'];
	text: string;
	day?: string;
}) => exec('POST', '/v1/health/notes', note);

export const removeNote = (id: string) => exec('DELETE', `/v1/health/notes/${segment(id)}`);

export const restoreNote = (id: string) => exec('POST', `/v1/health/notes/${segment(id)}/restore`);

/** A removed workout stays removed when Apple Health sends it again. */
export const removeHealthWorkout = (id: string) =>
	exec('DELETE', `/v1/health/workouts/${segment(id)}`);

export const restoreHealthWorkout = (id: string) =>
	exec('POST', `/v1/health/workouts/${segment(id)}/restore`);
