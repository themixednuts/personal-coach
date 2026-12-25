/** Apple Health data an iPhone sent to coach-server, and the owner's notes for a doctor. */
import { Effect } from 'effect';
import { isoDay, plusDays } from '#lib/dates.js';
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

type Dated<T> = T & { date: string };

/**
 * What Apple Health measured and what was logged in Train on the days `first` to `last`, each on
 * the day it began where it was done.
 */
export const readAllWorkouts = (first: string, last: string) =>
	// A day begins up to a day earlier or later elsewhere.
	get(
		`/v1/health/workouts?from=${plusDays(first, -1)}T00:00:00Z&to=${plusDays(last, 2)}T00:00:00Z`,
		HealthWorkouts
	).pipe(
		Effect.map((all) => {
			const onDays = <T extends { readonly startedAt: string }>(rows: readonly T[]): Dated<T>[] =>
				rows
					.map((row) => ({ ...row, date: isoDay(row.startedAt) }))
					.filter(({ date }) => first <= date && date <= last);
			return {
				workouts: onDays<HealthWorkout>(all.workouts),
				sessions: onDays<LoggedSession>(all.sessions)
			};
		})
	);

export const readHealthWorkouts = (first: string, last: string) =>
	Effect.map(readAllWorkouts(first, last), ({ workouts }) => workouts);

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
