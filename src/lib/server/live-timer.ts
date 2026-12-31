/**
 * The running workout on the phone's lock screen (`/v1/live-timer`), shown by another app that the
 * owner connects with a key from it. Not in the action catalog: these are the owner's own presses.
 *
 * The key goes to coach-server once and never comes back.
 */
import { Effect, Schema } from 'effect';
import { exec, get, send } from './effect/http.js';

const LiveTimer = Schema.Struct({
	on: Schema.Boolean,
	addedAt: Schema.String,
	/** When the app last took an update. */
	lastSentAt: Schema.NullOr(Schema.String),
	/** The key isn't taken any more, or the last update didn't arrive. */
	problem: Schema.NullOr(Schema.Literals(['refused', 'failed'])),
	/** This month's updates, which that app gives away up to `limit`. */
	used: Schema.Number,
	limit: Schema.NullOr(Schema.Number),
	/** With this many left it shows only the workout's time. */
	simpleFrom: Schema.Number,
	resetsOn: Schema.String
});
export type LiveTimer = typeof LiveTimer.Type;

/** Null before a key was given. */
export const LiveTimerState = Schema.Struct({ timer: Schema.NullOr(LiveTimer) });

export const readLiveTimer = get('/v1/live-timer', LiveTimerState).pipe(
	Effect.map(({ timer }) => timer)
);

/** `origin` is where a tap on it opens the app. */
export const connectLiveTimer = (key: string, origin: string) =>
	send('PUT', '/v1/live-timer', { key, origin }, LiveTimerState);

export const switchLiveTimer = (on: boolean) => exec('PUT', '/v1/live-timer/on', { on });

/** Takes it off the lock screen and forgets the key. */
export const removeLiveTimer = exec('DELETE', '/v1/live-timer');
