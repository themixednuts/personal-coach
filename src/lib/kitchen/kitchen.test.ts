import { describe, expect, it } from 'vite-plus/test';
import type { PantryItem } from '#lib/server/pantry.js';
import { eventText, leftText } from './history.js';
import { due, foods, soonest, totalText } from './shelf.js';

const batch = (over: Partial<PantryItem>): PantryItem => ({
	id: 'a',
	gtin: null,
	name: 'Milk',
	foodKey: 'milk',
	quantity: 1,
	approximate: false,
	unit: 'carton',
	each: null,
	location: 'fridge',
	expiresOn: null,
	openedOn: null,
	cookId: null,
	addedAt: '2026-12-20T12:00:00.000Z',
	updatedAt: '2026-12-20T12:00:00.000Z',
	seenAt: '2026-12-20T12:00:00.000Z',
	lastEvent: 1,
	deletedAt: null,
	version: 1,
	price: null,
	...over
});

describe('the shelf', () => {
	it('shows one tile per food, without what ran out, and leftovers on their own', () => {
		const list = foods([
			batch({ id: 'new', expiresOn: '2026-12-30' }),
			batch({ id: 'old', expiresOn: '2026-12-25' }),
			batch({ id: 'open', openedOn: '2026-12-20', expiresOn: '2026-12-29' }),
			batch({ id: 'gone', quantity: 0 }),
			batch({ id: 'left', cookId: 'c1', unit: 'serving' })
		]);
		expect(list.map((food) => food.batches.map((b) => b.id))).toEqual([
			['open', 'old', 'new'],
			['left']
		]);
	});
	it('adds up only within one unit, and never counts unknown as none', () => {
		expect(totalText([batch({ quantity: 2 }), batch({ quantity: 0.5 })])).toBe('2.5 cartons');
		expect(totalText([batch({}), batch({ quantity: 300, unit: 'ml', approximate: true })])).toBe(
			'1 carton + about 300 ml'
		);
		expect(totalText([batch({}), batch({ quantity: null })])).toBe('1 carton + some');
	});
	it("goes by the owner's dates, and the USDA's rule only for undated leftovers in the fridge", () => {
		const on = (expiresOn: string) => due(batch({ expiresOn }), '2026-12-24');
		expect(on('2026-12-23')).toMatchObject({ soon: true, text: 'past its date, Dec 23' });
		expect(on('2026-12-24')!.text).toBe('use today');
		expect(on('2026-12-27')).toMatchObject({ soon: true, estimated: false });
		expect(on('2026-12-28')).toMatchObject({ soon: false, text: 'use by Dec 28' });
		const left = batch({ cookId: 'c1' });
		expect(due(left, '2026-12-22')).toMatchObject({
			estimated: true,
			text: 'about Dec 24 at the latest (USDA)'
		});
		expect(due(left, '2026-12-26')!.text).toContain('cooked 6 days ago');
		expect(due({ ...left, location: 'freezer' }, '2026-12-26')).toBeNull();
		expect(due(batch({}), '2026-12-26')).toBeNull();
	});
	it('names the first batch that is due', () => {
		expect(soonest([batch({}), batch({ expiresOn: '2027-02-01' })], '2026-12-24')?.text).toBe(
			'use by Feb 1'
		);
	});
});

describe('history', () => {
	const line = {
		amount: null,
		amountUnit: null,
		unit: 'g',
		after: null,
		approximate: false,
		details: [],
		cook: null
	};
	it('says what happened, and what was left', () => {
		const cook = { id: 'c', recipeId: 'r', recipeName: 'Stew' };
		const cooked = {
			...line,
			kind: 'cooked',
			amount: 200,
			amountUnit: 'g',
			after: 100,
			cook
		} as const;
		expect(eventText(cooked)).toBe('Cooked Stew: took 200 g');
		expect(leftText(cooked)).toBe('100 g left');
		expect(eventText({ ...line, kind: 'added' })).toBe('Added, amount not known');
		expect(eventText({ ...line, kind: 'used', after: 0 })).toBe('All gone');
		expect(eventText({ ...line, kind: 'counted', after: 300, approximate: true })).toBe(
			'Counted: about 300 g'
		);
		const each = { field: 'each', from: null, to: '400 g' } as const;
		expect(eventText({ ...line, kind: 'counted', after: 3, unit: 'can', details: [each] })).toBe(
			'Counted: 3 cans, one holds 400 g'
		);
		expect(
			eventText({
				...line,
				kind: 'moved',
				details: [{ field: 'location', from: 'fridge', to: 'freezer' }]
			})
		).toBe('Moved to the freezer');
	});
});
