import { assert, describe, it } from '@effect/vitest';
import { Duration, Effect, Fiber, Option, Redacted, Schema } from 'effect';
import { TestClock } from 'effect/testing';
import { CoachApi } from './http.js';
import { whenAvailable } from './errors.js';
import { decodeForm } from './form.js';
import { fakeCoachApi, json, type Reply } from './testing.js';

const Thing = Schema.Struct({ id: Schema.String, grams: Schema.NullOr(Schema.Number) });

/** Runs `program` against a fake server, moving the test clock far enough for any backoff. */
const against = <A, E>(reply: Reply, program: Effect.Effect<A, E, CoachApi>, config = {}) => {
	const api = fakeCoachApi(reply, config);
	return Effect.gen(function* () {
		const fiber = yield* Effect.forkChild(Effect.provide(program, api.layer));
		yield* TestClock.adjust(Duration.minutes(1));
		return { exit: yield* Fiber.await(fiber), seen: api.seen };
	});
};

const get = Effect.gen(function* () {
	return yield* (yield* CoachApi).get('/v1/things/1', Thing);
});
const failureOf = <A, E>(exit: import('effect').Exit.Exit<A, E>) => {
	assert.isTrue(exit._tag === 'Failure', 'expected a failure');
	if (exit._tag !== 'Failure') throw new Error('unreachable');
	const reason = exit.cause.reasons.find((r) => r._tag === 'Fail');
	if (!reason || reason._tag !== 'Fail') throw new Error('no typed failure');
	return reason.error as E;
};

describe('CoachApi', () => {
	it.effect('decodes a 2xx body through its contract and sends the request headers', () =>
		Effect.gen(function* () {
			const { exit, seen } = yield* against(() => json({ id: '1', grams: null }), get, {
				internalToken: Option.some(Redacted.make('s3cret'))
			});
			assert.deepStrictEqual(exit._tag === 'Success' ? exit.value : null, { id: '1', grams: null });
			assert.strictEqual(seen[0].url, 'http://coach.test/v1/things/1');
			assert.strictEqual(seen[0].headers.accept, 'application/json');
			assert.match(seen[0].headers['x-request-id'], /^[0-9a-f-]{36}$/);
			assert.strictEqual(seen[0].headers['x-coach-internal-token'], 's3cret');
		})
	);

	it.effect('a body that breaks the contract is a CoachDecodeError, never null', () =>
		Effect.gen(function* () {
			const { exit } = yield* against(() => json({ id: 1 }), get);
			const error = failureOf(exit);
			assert.strictEqual(error._tag, 'CoachDecodeError');
		})
	);

	it.effect('422 carries field errors; 409 carries revisions; 404 is not retried', () =>
		Effect.gen(function* () {
			const invalid = failureOf(
				(yield* against(
					() =>
						json(
							{
								message: 'Check the amount.',
								errors: [{ field: 'grams', message: 'Must be positive.' }]
							},
							422
						),
					get
				)).exit
			);
			assert.strictEqual(invalid._tag, 'CoachValidationError');
			if (invalid._tag === 'CoachValidationError')
				assert.deepStrictEqual(invalid.fields, { grams: 'Must be positive.' });

			const conflict = failureOf(
				(yield* against(
					() =>
						json({ message: 'Changed elsewhere.', expectedRevision: 2, actualRevision: 3 }, 409),
					get
				)).exit
			);
			assert.strictEqual(conflict._tag, 'CoachConflictError');
			if (conflict._tag === 'CoachConflictError') assert.strictEqual(conflict.actualRevision, 3);

			const missing = yield* against(() => json({ message: 'No such thing.' }, 404), get);
			const notFound = failureOf(missing.exit);
			assert.strictEqual(notFound._tag, 'CoachHttpError');
			assert.strictEqual(missing.seen.length, 1);
		})
	);

	it.effect('GET retries transient failures with backoff, then succeeds', () =>
		Effect.gen(function* () {
			const { exit, seen } = yield* against(
				(_, attempt) =>
					attempt === 1 ? 'network' : attempt === 2 ? json({}, 503) : json({ id: '1', grams: 5 }),
				get
			);
			assert.strictEqual(exit._tag, 'Success');
			assert.strictEqual(seen.length, 3);
		})
	);

	it.effect('retries stop at the configured limit', () =>
		Effect.gen(function* () {
			const { exit, seen } = yield* against(() => 'network', get, { retries: 2 });
			assert.strictEqual(failureOf(exit)._tag, 'CoachNetworkError');
			assert.strictEqual(seen.length, 3);
		})
	);

	it.effect('a write is retried only when its body carries a requestId', () =>
		Effect.gen(function* () {
			const post = (body: unknown) =>
				Effect.gen(function* () {
					return yield* (yield* CoachApi).exec('POST', '/v1/things', body);
				});
			const plain = yield* against(() => json({}, 503), post({ grams: 5 }));
			assert.strictEqual(failureOf(plain.exit)._tag, 'CoachHttpError');
			assert.strictEqual(plain.seen.length, 1);

			const keyed = yield* against(
				(_, attempt) => (attempt === 1 ? json({}, 503) : new Response(null, { status: 204 })),
				post({ requestId: 'r-1', grams: 5 })
			);
			assert.strictEqual(keyed.exit._tag, 'Success');
			assert.strictEqual(keyed.seen.length, 2);
			assert.deepStrictEqual(keyed.seen[1].body, { requestId: 'r-1', grams: 5 });
		})
	);

	it.effect('one timeout covers every attempt', () =>
		Effect.gen(function* () {
			const { exit, seen } = yield* against(() => 'hang', get, { timeout: Duration.seconds(2) });
			assert.strictEqual(failureOf(exit)._tag, 'CoachTimeoutError');
			assert.strictEqual(seen.length, 1);
		})
	);

	it.effect('interrupting the program (an aborted request) stops the call', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(() => 'hang');
			const fiber = yield* Effect.forkChild(Effect.provide(get, api.layer));
			yield* TestClock.adjust(Duration.millis(10));
			yield* Fiber.interrupt(fiber);
			const exit = yield* Fiber.await(fiber);
			assert.isTrue(
				exit._tag === 'Failure' && exit.cause.reasons.some((r) => r._tag === 'Interrupt')
			);
		})
	);
});

describe('whenAvailable', () => {
	it.effect('reads unreachable, 5xx and 404 as null', () =>
		Effect.gen(function* () {
			for (const reply of [() => 'network' as const, () => json({}, 500), () => json({}, 404)]) {
				const { exit } = yield* against(reply, whenAvailable(get));
				assert.isTrue(exit._tag === 'Success' && exit.value === null);
			}
		})
	);

	it.effect('never hides a contract mismatch or a rejection as null', () =>
		Effect.gen(function* () {
			const drift = yield* against(() => json({ id: 7 }), whenAvailable(get));
			assert.strictEqual(failureOf(drift.exit)._tag, 'CoachDecodeError');
			const forbidden = yield* against(() => json({ message: 'No.' }, 403), whenAvailable(get));
			assert.strictEqual(failureOf(forbidden.exit)._tag, 'CoachHttpError');
		})
	);
});

describe('stream', () => {
	it.effect('relays any status and body as-is, without retrying writes', () =>
		Effect.gen(function* () {
			const upload = Effect.gen(function* () {
				return yield* (yield* CoachApi).stream('POST', '/v1/media', {
					headers: new Headers({ 'content-type': 'image/jpeg', 'x-media-kind': 'photo' }),
					body: new Blob([new Uint8Array([1, 2, 3])])
				});
			});
			const { exit, seen } = yield* against(
				() => new Response('Too large.', { status: 413 }),
				upload
			);
			assert.isTrue(exit._tag === 'Success');
			if (exit._tag !== 'Success') return;
			assert.strictEqual(exit.value.status, 413);
			assert.strictEqual(yield* Effect.promise(() => exit.value.text()), 'Too large.');
			assert.strictEqual(seen.length, 1);
			assert.strictEqual(seen[0].headers['x-media-kind'], 'photo');
		})
	);
});

describe('decodeForm', () => {
	const Weight = Schema.Struct({
		kg: Schema.NumberFromString.check(
			Schema.isGreaterThan(0, { message: 'Enter a weight above 0.' })
		),
		note: Schema.optional(Schema.String)
	});

	it.effect('decodes a valid form', () =>
		Effect.gen(function* () {
			const form = new FormData();
			form.set('kg', '81.4');
			assert.deepStrictEqual(yield* decodeForm(Weight)(form), { kg: 81.4 });
		})
	);

	it.effect('fails with per-field messages', () =>
		Effect.gen(function* () {
			const form = new FormData();
			form.set('kg', '-2');
			const error = yield* Effect.flip(decodeForm(Weight)(form));
			assert.strictEqual(error._tag, 'CoachValidationError');
			assert.deepStrictEqual(error.fields, { kg: 'Enter a weight above 0.' });
			assert.strictEqual(error.message, 'Enter a weight above 0.');
		})
	);
});
