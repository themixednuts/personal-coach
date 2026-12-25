/** Apple Health: the calls, and that unknown stays unknown and nothing counts twice. */
import { assert, describe, it } from '@effect/vitest';
import { Effect } from 'effect';
import {
	besideSessions,
	inWords,
	latestProblem,
	measures,
	type HealthWorkout
} from '#lib/health.js';
import { fakeCoachApi, json } from './effect/testing.js';
import { readHealthWorkouts, readReceived, removeHealthWorkout } from './health.js';

const run: HealthWorkout = {
	id: 'w1',
	activity: 'Running',
	startedAt: '2026-12-05T23:30:00.000-06:00',
	endedAt: '2026-12-06T00:35:00.000-06:00',
	activeKcal: null,
	avgBpm: null,
	maxBpm: null,
	distanceM: null,
	sourceName: 'Apple Watch',
	sessionId: null
};
const receipt = {
	kind: 'workout' as const,
	receivedAt: '2026-12-05T18:10:00.000Z',
	sender: 'Apple Health key',
	answer: '1 workout added.',
	problem: '1 workout refused.',
	problemAt: '2026-12-05T18:09:58.000Z',
	oldestAt: run.startedAt,
	newestAt: run.startedAt,
	sendAgain: false,
	arrivedUpTo: null,
	quiet: false
};

const mail = {
	received: [receipt],
	test: null,
	later: [{ kind: 'vo2_max', receivedAt: run.startedAt }]
};

describe('calls to /v1/health', () => {
	it.effect('reads what arrived and the workouts, and removes one', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(({ url, method }) =>
				method === 'DELETE'
					? new Response(null, { status: 204 })
					: json(url.includes('received') ? mail : { workouts: [run], sessions: [] })
			);
			assert.deepStrictEqual(yield* Effect.provide(readReceived, api.layer), mail);
			const range = readHealthWorkouts('2026-12-01', '2026-12-07');
			assert.deepStrictEqual(yield* Effect.provide(range, api.layer), [
				{ ...run, date: '2026-12-05' }
			]);
			// Only what is on those days, by the clock of the place it was done.
			const before = readHealthWorkouts('2026-12-06', '2026-12-07');
			assert.deepStrictEqual(yield* Effect.provide(before, api.layer), []);
			yield* Effect.provide(removeHealthWorkout('a/b'), api.layer);
			assert.deepStrictEqual(
				api.seen.map((s) => `${s.method} ${new URL(s.url).pathname}${new URL(s.url).search}`),
				[
					'GET /v1/health/received',
					'GET /v1/health/workouts?from=2026-11-30T00:00:00Z&to=2026-12-09T00:00:00Z',
					'GET /v1/health/workouts?from=2026-12-05T00:00:00Z&to=2026-12-09T00:00:00Z',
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
	assert.match(measures({ ...run, avgBpm: 141, maxBpm: 176 }), /· 141 bpm average, 176 highest$/);
	assert.match(measures({ ...run, maxBpm: 176 }), /· 176 bpm highest$/);
});

it('a workout that covers a session goes with it and the rest stand alone', () => {
	const gym = { ...run, id: 'w2', sessionId: 's1' };
	const older = { ...run, id: 'w3', sessionId: 'not shown' };
	const { withSession, alone } = besideSessions([run, gym, older], [{ id: 's1' }]);
	assert.deepStrictEqual(withSession.get('s1'), [gym]);
	assert.deepStrictEqual(alone, [run, older]);
});

it('a problem shows for a week, with its own time', () => {
	const now = Date.parse('2026-12-10T18:00:00Z');
	const problem = { text: '1 workout refused.', at: receipt.problemAt };
	assert.deepStrictEqual(latestProblem(receipt, now), problem);
	assert.isNull(latestProblem(receipt, Date.parse('2026-12-13T18:00:00Z')));
	assert.isNull(latestProblem({ ...receipt, problem: null, problemAt: null }, now));
});

it('lists kinds as a sentence would', () => {
	assert.strictEqual(inWords([]), '');
	assert.strictEqual(inWords(['Steps']), 'steps');
	assert.strictEqual(inWords(['Steps', 'Sleep']), 'steps and sleep');
	assert.strictEqual(inWords(['Heart rate', 'Steps', 'Sleep']), 'heart rate, steps and sleep');
});
