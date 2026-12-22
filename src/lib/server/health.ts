/** Apple Health data the iPhone's Shortcuts app sent to coach-server. */
import { Effect } from 'effect';
import type { HealthWorkout, Received } from '#lib/health.js';
import { HealthReceived, HealthWorkouts } from './contracts/health.js';
import { exec, get, segment } from './effect/http.js';

export const readReceived = get('/v1/health/received', HealthReceived).pipe(
	Effect.map(({ received }): readonly Received[] => received)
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
