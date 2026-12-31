/** Correcting logged weights: what the form sends, and what its answer needs for Undo. */
import { assert, describe, it } from '@effect/vitest';
import { Effect } from 'effect';
import { afterEach, vi } from 'vite-plus/test';
import { unknownSizes } from '#lib/fitness/gear.js';
import { fakeCoachApi, json } from './effect/testing.js';
import { askAfter, correctLogged } from './gear-correction.js';

vi.mock('$app/env/private', () => ({
	COACH_API_URL: 'http://coach.test',
	COACH_INTERNAL_TOKEN: ''
}));
afterEach(() => vi.unstubAllGlobals());

const url = new URL('http://localhost/train/plan/places/home?from=setup&/save');
const before = {
	...unknownSizes,
	kettlebells: [{ weight: 20, unit: 'lb' as const, count: 2 }]
};
const set = {
	id: 's1',
	version: 2,
	exerciseId: 'goblet-squat',
	name: 'Goblet Squat',
	day: '2026-12-26'
};
const group = {
	gear: 'kettlebell',
	from: { weight: 20, unit: 'lb' },
	to: [{ weight: 15, unit: 'lb' }],
	sets: [set]
};

describe('the question', () => {
	it.effect('stands in the address after a save, and only when there is something to ask', () =>
		Effect.gen(function* () {
			const asks = fakeCoachApi(() => json({ groups: [group], workout: null }));
			const to = yield* Effect.provide(askAfter(url, 'home', before), asks.layer);
			const query = new URL(to ?? '', url).searchParams;
			assert.deepStrictEqual([...query.keys()], ['from', 'was']);
			assert.deepStrictEqual(JSON.parse(query.get('was') ?? '').kettlebells, before.kettlebells);
			const quiet = fakeCoachApi(() => json({ groups: [], workout: null }));
			assert.isNull(yield* Effect.provide(askAfter(url, 'home', before), quiet.layer));
		})
	);
});

describe('the answer', () => {
	const send = async (fields: [string, string][], answer: object, status = 200) => {
		const bodies: unknown[] = [];
		const body = new FormData();
		for (const [name, value] of fields) body.append(name, value);
		const server = async (input: RequestInfo | URL, init?: RequestInit) => {
			bodies.push(await new Request(input, init).json());
			return json(answer, status);
		};
		vi.stubGlobal('fetch', server);
		const request = new Request(url, { method: 'POST', body });
		const result = await correctLogged({ request, fetch: server }, 'home');
		return { result, bodies };
	};
	const picked: [string, string][] = [
		['group', '0'],
		['from:0', '20 lb'],
		['to:0', '15 lb'],
		['sets:0', 's1:2,s2:1'],
		['group', '1'],
		['from:1', ''],
		['to:1', '15 lb'],
		['workout', 'w1']
	];

	it('sends the picked sets only, and gives back their new versions', async () => {
		const { result, bodies } = await send(picked, {
			sets: [
				{ id: 's1', version: 3 },
				{ id: 's2', version: 2 }
			]
		});
		assert.deepStrictEqual(bodies, [
			{
				place: 'home',
				changes: [
					{
						to: { weight: 15, unit: 'lb' },
						sets: [
							{ id: 's1', version: 2 },
							{ id: 's2', version: 1 }
						]
					}
				],
				workout: true
			}
		]);
		assert.deepStrictEqual(result, {
			corrected: {
				undone: false,
				workout: true,
				groups: [{ from: '20 lb', to: '15 lb', sets: ['s1:3', 's2:2'] }]
			}
		});
	});

	it('Undo of sets that had no weight takes it away again', async () => {
		const { bodies } = await send(
			[
				['undo', '1'],
				['group', '0'],
				['from:0', '15 lb'],
				['to:0', ''],
				['sets:0', 's1:3']
			],
			{ sets: [{ id: 's1', version: 4 }] }
		);
		assert.deepNestedInclude(bodies[0] as object, { 'changes[0].to': null });
	});

	it('nothing picked sends nothing', async () => {
		const { result, bodies } = await send([['group', '0']], {});
		assert.lengthOf(bodies, 0);
		assert.propertyVal(result, 'status', 422);
	});
});
