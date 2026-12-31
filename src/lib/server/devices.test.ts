/** Settings > Devices: the calls it makes, what became of a code, and that the code never leaks. */
import { assert, describe, it } from '@effect/vitest';
import { Effect } from 'effect';
import { actionNames } from '#lib/actions/catalog.js';
import { codeState, lastUsed, timeLeft, type Device, type DeviceList } from '#lib/devices.js';
import { globalToolNames } from '#lib/webmcp/use.svelte.js';
import {
	cancelPairingCode,
	createPairingCode,
	createHealthKey,
	createWidgetKey,
	readDevices,
	removeDevice
} from './devices.js';
import { fakeCoachApi, json } from './effect/testing.js';

const phone: Device = {
	id: 'd1',
	name: 'Phone',
	platform: 'iphone',
	pairedAt: '2026-12-22T10:04:00.000Z',
	lastUsedAt: null
};
const expiresAt = '2026-12-22T10:10:00.000Z';
const at = (time: string) => Date.parse(`2026-12-22T${time}Z`);
const list = (change: Partial<DeviceList> = {}): DeviceList => ({
	devices: [],
	pairing: null,
	canPair: true,
	...change
});

describe('calls to /v1/devices', () => {
	it.effect('reads the list', () =>
		Effect.gen(function* () {
			const body = list({ devices: [phone], pairing: { expiresAt, attemptsLeft: 4 } });
			const api = fakeCoachApi(() => json(body));
			const answer = yield* Effect.provide(readDevices, api.layer);
			assert.strictEqual(answer.kind, 'ready');
			if (answer.kind === 'ready') assert.deepStrictEqual(answer.list, body);
			assert.strictEqual(new URL(api.seen[0].url).pathname, '/v1/devices');
		})
	);

	it.effect('a server that is down is unavailable, not an empty list', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(() => json({ message: 'down' }, 503), { retries: 0 });
			const answer = yield* Effect.provide(readDevices, api.layer);
			assert.strictEqual(answer.kind, 'unavailable');
		})
	);

	it.effect("a wrong token is explained as the web app's, not a device's", () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(() =>
				json({ code: 'unauthorized', message: 'Pair this device in Settings > Devices.' }, 401)
			);
			const error = yield* Effect.flip(Effect.provide(readDevices, api.layer));
			assert.strictEqual(error._tag, 'CoachHttpError');
			if (error._tag === 'CoachHttpError') assert.include(error.message, 'COACH_INTERNAL_TOKEN');
		})
	);

	it.effect('creates a code once: a failure is never retried', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(() => json({ message: 'down' }, 503));
			yield* Effect.flip(Effect.provide(createPairingCode, api.layer));
			assert.strictEqual(api.seen.length, 1);
			assert.strictEqual(api.seen[0].method, 'POST');
			assert.strictEqual(new URL(api.seen[0].url).pathname, '/v1/devices/pairing-code');
		})
	);

	it.effect('an unexpected answer with the code in it is reported without the code', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(() => json({ code: { text: 'SECRE-TC0DE' }, expiresAt }, 201));
			const error = yield* Effect.flip(Effect.provide(createPairingCode, api.layer));
			assert.strictEqual(error._tag, 'CoachDecodeError');
			assert.notInclude(JSON.stringify(error) + String(error), 'SECRE');
		})
	);

	for (const [create, path] of [
		[createHealthKey, '/v1/devices/apple-health'],
		[createWidgetKey, '/v1/devices/widget']
	] as const)
		it.effect(`creates a key at ${path} once, and never reports it`, () =>
			Effect.gen(function* () {
				const down = fakeCoachApi(() => json({ message: 'down' }, 503));
				yield* Effect.flip(Effect.provide(create, down.layer));
				assert.strictEqual(down.seen.length, 1);
				assert.strictEqual(new URL(down.seen[0].url).pathname, path);
				const odd = fakeCoachApi(() => json({ token: { text: 'SECRET' } }, 201));
				const error = yield* Effect.flip(Effect.provide(create, odd.layer));
				assert.notInclude(JSON.stringify(error) + String(error), 'SECRET');
			})
		);

	it.effect('removes and cancels; a device already gone counts as removed', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi((seen) =>
				seen.url.endsWith('pairing-code')
					? new Response(null, { status: 204 })
					: json({ code: 'notFound', message: 'Unknown device.' }, 404)
			);
			yield* Effect.provide(removeDevice('a/b'), api.layer);
			yield* Effect.provide(cancelPairingCode, api.layer);
			assert.deepStrictEqual(
				api.seen.map((s) => `${s.method} ${new URL(s.url).pathname}`),
				['DELETE /v1/devices/a%2Fb', 'DELETE /v1/devices/pairing-code']
			);
		})
	);
});

describe('what became of a code', () => {
	const open = { expiresAt, attemptsLeft: 3 };
	it('open, with the tries left', () =>
		assert.deepStrictEqual(codeState(expiresAt, list({ pairing: open }), at('10:01:00')), {
			kind: 'open',
			attemptsLeft: 3
		}));
	it('paired by the device added while it was open', () =>
		assert.deepStrictEqual(codeState(expiresAt, list({ devices: [phone] }), at('10:05:00')), {
			kind: 'paired',
			device: phone
		}));
	it('an Apple Health key created meanwhile did not use it', () =>
		assert.strictEqual(
			codeState(
				expiresAt,
				list({
					devices: [
						{ ...phone, platform: 'appleHealth' },
						{ ...phone, id: 'd2', platform: 'widget' }
					],
					pairing: open
				}),
				at('10:05:00')
			).kind,
			'open'
		));
	it('a device paired with an earlier code is not this one', () =>
		assert.strictEqual(
			codeState(
				expiresAt,
				list({ devices: [{ ...phone, pairedAt: '2026-12-22T09:59:59.999Z' }] }),
				at('10:11:00')
			).kind,
			'expired'
		));
	it('expired once its time is up, even before the server says so', () =>
		assert.strictEqual(
			codeState(expiresAt, list({ pairing: open }), at('10:10:00')).kind,
			'expired'
		));
	it('locked only when one try was left; otherwise just stopped', () => {
		assert.strictEqual(codeState(expiresAt, list(), at('10:05:00'), 1).kind, 'locked');
		assert.strictEqual(codeState(expiresAt, list(), at('10:05:00'), 4).kind, 'stopped');
		assert.strictEqual(codeState(expiresAt, list(), at('10:05:00')).kind, 'stopped');
	});
	it('replaced when another code is open', () =>
		assert.strictEqual(
			codeState(
				expiresAt,
				list({ pairing: { expiresAt: '2026-12-22T10:12:00.000Z', attemptsLeft: 5 } }),
				at('10:05:00')
			).kind,
			'replaced'
		));
	it('counts down to 0:00 and stays there', () => {
		assert.strictEqual(timeLeft(expiresAt, at('10:00:00')), '10:00');
		assert.strictEqual(timeLeft(expiresAt, at('10:09:59.500')), '0:01');
		assert.strictEqual(timeLeft(expiresAt, at('10:20:00')), '0:00');
	});
});

it('a device that was never used has no date or time', () => {
	assert.strictEqual(lastUsed(phone, at('12:00:00')), 'Not used yet');
	const used = (lastUsedAt: string) => lastUsed({ ...phone, lastUsedAt }, at('12:00:00'));
	assert.strictEqual(used('2026-12-22T11:59:00.000Z'), 'Last used just now');
	assert.strictEqual(used('2026-12-22T11:15:00.000Z'), 'Last used 45 min ago');
	assert.strictEqual(used('2026-12-21T10:00:00.000Z'), 'Last used 1 day ago');
	assert.match(used('2026-12-01T12:00:00.000Z'), /^Last used Dec 1, 2026$/);
});

it('no action or WebMCP tool pairs, lists or removes a device', () => {
	for (const name of [...actionNames, ...globalToolNames])
		assert.notMatch(name, /device|pair(?!ed_with)|code$/);
});
