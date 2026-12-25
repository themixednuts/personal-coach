import { assert, describe, it } from '@effect/vitest';
import { aimMode, howText, loadAim, setsText } from './aim.js';

const planned = (over: Partial<Parameters<typeof setsText>[0]> = {}) => ({
	sets: 3,
	prescription: { kind: 'reps' as const, low: 6, high: 12 },
	prescriptionRule: 'primary' as const,
	perSide: false,
	version: 'full' as const,
	aim: null,
	...over
});
const aim = (loadLb: number | null, amounts: number[], step: 'up' | 'down' | null = null) => ({
	loadLb,
	amounts,
	step
});

describe('a target', () => {
	it('is a range, without a weight, until something was logged', () => {
		assert.strictEqual(setsText(planned()), '3 × 6–12');
		assert.strictEqual(loadAim(planned(), ['kettlebell'], 'lb'), '');
	});

	it('says every set, once when they are the same', () => {
		assert.strictEqual(setsText(planned({ aim: aim(35, [10, 10, 10]) })), '3 × 10');
		assert.strictEqual(setsText(planned({ aim: aim(35, [10, 10, 9]) })), '10, 10, 9');
		const hold = { kind: 'seconds' as const, low: 10, high: 30 };
		assert.strictEqual(
			setsText(planned({ prescription: hold, aim: aim(null, [20, 20]) })),
			'2 × 20 s'
		);
	});

	it('says what the weight does', () => {
		assert.strictEqual(loadAim(planned({ aim: aim(35, [8]) }), ['kettlebell'], 'lb'), '35 lb');
		assert.strictEqual(loadAim(planned({ aim: aim(44, [8]) }), ['kettlebell'], 'kg'), '20 kg');
		const pullUp = (load: number) => planned({ aim: aim(load, [5]) });
		assert.strictEqual(loadAim(pullUp(10), ['pullUpBar'], 'lb'), '+10 lb');
		assert.strictEqual(loadAim(pullUp(-40), ['pullUpBar'], 'lb'), '40 lb of help');
		assert.strictEqual(aimMode(pullUp(-40), ['pullUpBar']), 'assisted');
	});

	it('names a step when nobody said what the next weight is', () => {
		const one = planned({ aim: aim(35, [6], 'up') });
		assert.strictEqual(loadAim(one, ['machine'], 'lb'), 'one up from 35 lb');
	});

	it('says how to do it only when that is not plain', () => {
		assert.deepStrictEqual(howText(planned()), []);
		assert.deepStrictEqual(howText(planned({ version: 'slow', perSide: true })), [
			'3 seconds down',
			'each side'
		]);
	});
});
