import { assert, describe, it } from '@effect/vitest';
import { Effect } from 'effect';
import { fakeCoachApi, json } from './effect/testing.js';
import { lookupBarcode } from './foods.js';

const answers = import.meta.glob<unknown>(
	'/crates/coach-server/tests/fixtures/contracts/foods-barcode*.json',
	{ eager: true, import: 'default' }
);

const look = (file: string, status = 200) =>
	Effect.provide(
		lookupBarcode('9521234543220'),
		fakeCoachApi(() =>
			json(answers[`/crates/coach-server/tests/fixtures/contracts/${file}`], status)
		).layer
	);

describe('a barcode lookup', () => {
	it.effect('leaves what the source left out blank', () =>
		Effect.gen(function* () {
			assert.deepStrictEqual(yield* look('foods-barcode-sparse.json'), {
				prefill: {
					code: '9521234543220',
					name: null,
					brand: 'Sample Foods',
					portion: null,
					source: 'foodDatabase',
					calories: null,
					proteinG: null,
					carbsG: null,
					fatG: null,
					attribution: { text: 'Open Food Facts · ODbL', url: null }
				}
			});
		})
	);

	it.effect('fills in what one serving states, and no more', () =>
		Effect.gen(function* () {
			const found = yield* look('foods-barcode.json');
			assert.isTrue('prefill' in found);
			if (!('prefill' in found)) return;
			assert.strictEqual(found.prefill.portion, '125 g');
			assert.strictEqual(found.prefill.calories, 114);
			// The serving doesn't state fat; the per-100 g value is for another amount.
			assert.isNull(found.prefill.fatG);
		})
	);

	it.effect('says when no source knows the barcode', () =>
		Effect.gen(function* () {
			assert.property(yield* look('foods-barcode-unknown.json', 404), 'notFound');
		})
	);
});
