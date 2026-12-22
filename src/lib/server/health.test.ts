/** Apple Health: the calls, and that unknown stays unknown and nothing counts twice. */
import { assert, describe, it } from '@effect/vitest';
import { Effect } from 'effect';
import { besideSessions, latestProblem, measures, type HealthWorkout } from '#lib/health.js';
import { fakeCoachApi, json } from './effect/testing.js';
import { readHealthWorkouts, readReceived, removeHealthWorkout } from './health.js';

const run: HealthWorkout = {
	id: 'w1',
	activity: 'Running',
	startedAt: '2026-12-05T17:00:00.000Z',
	endedAt: '2026-12-05T18:05:00.000Z',
	activeKcal: null,
	avgBpm: null,
	distanceM: null,
	sourceName: 'Apple Watch',
	sessionId: null
};
const receipt = {
	kind: 'workout' as const,
	receivedAt: '2026-12-05T18:10:00.000Z',
	sender: 'Shortcuts on iPhone',
	answer: '1 workout added.',
	problem: '1 workout refused.',
	problemAt: '2026-12-05T18:09:58.000Z',
	kept: 3,
	newestAt: run.startedAt
};

describe('calls to /v1/health', () => {
	it.effect('reads what arrived and the workouts, and removes one', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(({ url, method }) =>
				method === 'DELETE'
					? new Response(null, { status: 204 })
					: json(url.includes('received') ? { received: [receipt] } : { workouts: [run] })
			);
			assert.deepStrictEqual(yield* Effect.provide(readReceived, api.layer), [receipt]);
			const range = readHealthWorkouts(
				new Date('2026-12-01T00:00Z'),
				new Date('2026-12-08T00:00Z')
			);
			assert.deepStrictEqual(yield* Effect.provide(range, api.layer), [run]);
			yield* Effect.provide(removeHealthWorkout('a/b'), api.layer);
			assert.deepStrictEqual(
				api.seen.map((s) => `${s.method} ${new URL(s.url).pathname}${new URL(s.url).search}`),
				[
					'GET /v1/health/received',
					'GET /v1/health/workouts?from=2026-12-01T00:00:00.000Z&to=2026-12-08T00:00:00.000Z',
					'DELETE /v1/health/workouts/a%2Fb'
				]
			);
		})
	);
});

it('a measure that never arrived is unknown, not zero', () => {
	assert.strictEqual(measures(run), '1 h 5 min · energy unknown · heart rate unknown');
	assert.strictEqual(
		measures({ ...run, activeKcal: 512, avgBpm: 141, distanceM: 8047 }),
		'1 h 5 min · 5.00 mi · 512 active kcal · 141 bpm average'
	);
});

it('a workout that covers a session goes with it and the rest stand alone', () => {
	const gym = { ...run, id: 'w2', sessionId: 's1' };
	const older = { ...run, id: 'w3', sessionId: 'not shown' };
	const { withSession, alone } = besideSessions([run, gym, older], [{ id: 's1' }]);
	assert.deepStrictEqual(withSession.get('s1'), [gym]);
	assert.deepStrictEqual(alone, [run, older]);
});

it('a problem shows for the run it happened in', () => {
	assert.strictEqual(latestProblem(receipt), '1 workout refused.');
	assert.isNull(latestProblem({ ...receipt, receivedAt: '2026-12-06T18:10:00.000Z' }));
	assert.isNull(latestProblem({ ...receipt, problem: null, problemAt: null }));
});
