/** Apple Health data an iPhone sent to coach-server. */
import { Effect } from 'effect';
import type { HealthMail, HealthWorkout } from '#lib/health.js';
import { HealthReceived, HealthWorkouts } from './contracts/health.js';
import { exec, get, segment } from './effect/http.js';

export const readReceived = get('/v1/health/received', HealthReceived).pipe(
	Effect.map((mail): HealthMail => mail)
);

/** Those that started from `from` until `to`. */
export const readHealthWorkouts = (from: Date, to: Date) =>
	get(`/v1/health/workouts?from=${from.toISOString()}&to=${to.toISOString()}`, HealthWorkouts).pipe(
		Effect.map(({ workouts }): readonly HealthWorkout[] => workouts)
	);

/** A removed workout stays removed when Apple Health sends it again. */
export const removeHealthWorkout = (id: string) =>
	exec('DELETE', `/v1/health/workouts/${segment(id)}`);

export const restoreHealthWorkout = (id: string) =>
	exec('POST', `/v1/health/workouts/${segment(id)}/restore`);
