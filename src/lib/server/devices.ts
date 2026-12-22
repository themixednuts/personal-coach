/**
 * Paired devices through coach-server (`/v1/devices`), for Settings > Devices only. Pairing and
 * removing are the owner's own presses: neither is in the action catalog, so no WebMCP tool,
 * voice command or agent can reach them.
 *
 * A pairing code is a secret. It goes from coach-server's one answer into the page that asked,
 * and nowhere else: never a URL, a cookie, a log line or an error message.
 */
import { Effect, Schema } from 'effect';
import { platforms, type DeviceList } from '#lib/devices.js';
import { CoachDecodeError, isNotFound, whenAvailable } from './effect/errors.js';
import { exec, get, segment, send } from './effect/http.js';

export const Devices = Schema.Struct({
	devices: Schema.Array(
		Schema.Struct({
			id: Schema.NonEmptyString,
			name: Schema.NonEmptyString,
			platform: Schema.Literals(platforms),
			pairedAt: Schema.String,
			lastUsedAt: Schema.NullOr(Schema.String)
		})
	),
	pairing: Schema.NullOr(Schema.Struct({ expiresAt: Schema.String, attemptsLeft: Schema.Number })),
	canPair: Schema.Boolean
});

const PairingCode = Schema.Struct({
	code: Schema.NonEmptyString,
	expiresAt: Schema.NonEmptyString
});

/**
 * `now` is the server's clock. It tells which of two answers is newer, and lets a browser with a
 * wrong clock still count down right.
 */
export type DevicesAnswer = { now: number } & (
	| { kind: 'ready'; list: DeviceList }
	| { kind: 'unavailable' }
);

export const readDevices = whenAvailable(get('/v1/devices', Devices)).pipe(
	Effect.map((list): DevicesAnswer => ({
		now: Date.now(),
		...(list ? { kind: 'ready', list } : { kind: 'unavailable' })
	}))
);
/** Creates a code, replacing any earlier one. Never retried: each call makes a new code. */
export const createPairingCode = send(
	'POST',
	'/v1/devices/pairing-code',
	undefined,
	PairingCode
).pipe(
	// A contract mismatch is logged, and its message can quote the body: the code.
	Effect.catchTag('CoachDecodeError', ({ method, path }) =>
		Effect.fail(new CoachDecodeError({ method, path, message: 'unexpected body (not shown)' }))
	)
);

export const cancelPairingCode = exec('DELETE', '/v1/devices/pairing-code');

/** Revokes a device. One that is already gone counts as removed. */
export const removeDevice = (id: string) =>
	exec('DELETE', `/v1/devices/${segment(id)}`).pipe(Effect.catchIf(isNotFound, () => Effect.void));
