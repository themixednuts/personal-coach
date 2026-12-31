/**
 * The browsers that get notifications about the workout (`/v1/notifications`). Turning them on and
 * off are the owner's own presses: neither is in the action catalog.
 *
 * Whoever knows a subscription could send to it, so it goes to coach-server and nowhere else.
 */
import { Effect, Schema } from 'effect';
import { exec, segment, send, get } from './effect/http.js';

export const NotifiedList = Schema.Struct({
	devices: Schema.Array(
		Schema.Struct({
			/** SHA-256 of its subscription's address, by which a browser knows its own. */
			id: Schema.NonEmptyString,
			name: Schema.NonEmptyString,
			addedAt: Schema.String,
			lastSentAt: Schema.NullOr(Schema.String)
		})
	)
});

/** What a browser hands out (`PushSubscription.toJSON()`). */
export const Subscription = Schema.Struct({
	endpoint: Schema.NonEmptyString,
	keys: Schema.Struct({ p256dh: Schema.NonEmptyString, auth: Schema.NonEmptyString })
});
type Subscription = typeof Subscription.Type;

export const readNotified = get('/v1/notifications', NotifiedList).pipe(
	Effect.map(({ devices }) => devices)
);

/** The public key a browser subscribes with. The first call makes the server's own. */
export const notificationKey = send(
	'POST',
	'/v1/notifications/key',
	undefined,
	Schema.Struct({ key: Schema.NonEmptyString })
);

/** `origin` is where that browser opens the app, for a tap on a notification. */
export const addNotified = (name: string, origin: string, { endpoint, keys }: Subscription) =>
	send(
		'POST',
		'/v1/notifications',
		{ name, origin, endpoint, keys },
		Schema.Struct({ id: Schema.NonEmptyString })
	);

/** One that is already gone counts as removed. */
export const removeNotified = (id: string) => exec('DELETE', `/v1/notifications/${segment(id)}`);

/** Whether that browser shows the workout now: then it needs no notification. */
export const showsWorkout = (id: string, visible: boolean) =>
	exec('PUT', `/v1/notifications/${segment(id)}/screen`, { visible });
