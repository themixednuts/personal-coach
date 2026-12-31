import { assert, describe, it } from '@effect/vitest';
import {
	draftOf,
	emptyDraft,
	emptyPart,
	filled,
	rescaled,
	supplementOf,
	typed,
	type DraftPart
} from './draft.js';

const powder: DraftPart = {
	...emptyPart(),
	name: 'Pretend powder',
	amount: '30',
	unit: 'g',
	calories: '120',
	proteinG: '24',
	per: '30',
	source: 'foodDatabase',
	productId: 'p1'
};

describe('the form for a shake or a supplement', () => {
	it('a blank value stays unknown, and is never zero', () => {
		assert.isNull(typed(' '));
		assert.strictEqual(typed('0'), 0);
		assert.strictEqual(typed('2,5'), 2.5);
		assert.isUndefined(typed('some'));
		const kept = supplementOf('shake', { name: '', often: 'daily', parts: [powder] }, null);
		assert.isFalse('problem' in kept);
		if ('problem' in kept) return;
		assert.strictEqual(kept.name, 'Pretend powder', 'named after what is in it');
		assert.deepStrictEqual(kept.parts[0].values, {
			calories: 120,
			proteinG: 24,
			carbsG: null,
			fatG: null
		});
	});

	it('values from a barcode follow the amount, typed ones stay', () => {
		const more = rescaled({ ...powder, amount: '45' });
		assert.strictEqual(more.calories, '180');
		assert.strictEqual(more.carbsG, '', 'unknown stays unknown');
		assert.strictEqual(rescaled(more).calories, '180', 'only once');
		const byHand = { ...powder, per: '', amount: '45' };
		assert.strictEqual(rescaled(byHand).calories, '120');
	});

	it('a barcode fills the empty part, else adds one', () => {
		assert.deepStrictEqual(filled([emptyPart()], powder), [powder]);
		assert.lengthOf(filled([powder], powder), 2);
	});

	it('an empty part of a shake is left out, and a supplement is its own part', () => {
		const draft = { ...emptyDraft('shake'), parts: [powder, emptyPart()] };
		const shake = supplementOf('shake', draft, null);
		assert.isTrue(!('problem' in shake) && shake.parts.length === 1);
		assert.isTrue('problem' in supplementOf('shake', emptyDraft('shake'), null));
		const creatine = supplementOf(
			'supplement',
			{ ...emptyDraft('supplement'), name: 'Creatine' },
			{ when: 'before' }
		);
		assert.isTrue(!('problem' in creatine) && creatine.parts[0].name === 'Creatine');
		assert.deepInclude(creatine, { often: 'daily', started: { when: 'before' } });
	});

	it('opening one and saving it changes nothing', () => {
		const kept = supplementOf('shake', { name: 'Mix', often: 'whenever', parts: [powder] }, null);
		assert.isFalse('problem' in kept);
		if (!('problem' in kept))
			assert.deepStrictEqual(supplementOf('shake', draftOf(kept), null), kept);
	});
});
