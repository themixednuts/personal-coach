/**
 * Paired devices through coach-server (`/v1/devices`), for Settings only. Pairing and
 * removing are the owner's own presses: neither is in the action catalog, so no WebMCP tool,
 * voice command or agent can reach them.
 *
 * A pairing code is a secret, and so is a key. Each goes from coach-server's one
 * answer into the page that asked, and nowhere else: never a URL, a cookie, a log line or an error
 * message.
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

const Key = Schema.Struct({ token: Schema.NonEmptyString });

export const readDevices = whenAvailable(get('/v1/devices', Devices)).pipe(
	Effect.map((list): DevicesAnswer => ({
		now: Date.now(),
		...(list ? { kind: 'ready', list } : { kind: 'unavailable' })
	}))
);

/** A call that answers with a secret. Never retried: each one makes another. */
const create = <A, I>(path: string, contract: Schema.Codec<A, I>) =>
	send('POST', path, undefined, contract).pipe(
		// A contract mismatch is logged, and its message can quote the body: the secret.
		Effect.catchTag('CoachDecodeError', ({ method, path }) =>
			Effect.fail(new CoachDecodeError({ method, path, message: 'unexpected body (not shown)' }))
		)
	);

/** Creates a code, replacing any earlier one. */
export const createPairingCode = create('/v1/devices/pairing-code', PairingCode);

/** Creates a key for whatever sends Apple Health data. It can only add that data. */
export const createHealthKey = create('/v1/devices/apple-health', Key);

/** Creates a key for a widget. It can only read what the widget shows. */
export const createWidgetKey = create('/v1/devices/widget', Key);

export const cancelPairingCode = exec('DELETE', '/v1/devices/pairing-code');

/** Revokes a device. One that is already gone counts as removed. */
export const removeDevice = (id: string) =>
	exec('DELETE', `/v1/devices/${segment(id)}`).pipe(Effect.catchIf(isNotFound, () => Effect.void));
