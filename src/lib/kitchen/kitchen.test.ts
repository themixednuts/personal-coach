import { describe, expect, it } from 'vite-plus/test';
import type { PantryItem } from '#lib/server/pantry.js';
import { measuredText } from './amounts.js';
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

describe('an amount to measure', () => {
	const read = (quantity: number, unit: string | null, quantityMax: number | null = null) =>
		measuredText({ quantity, quantityMax, unit });
	it('reads as cups and spoons are marked', () => {
		expect([
			read(1.5, 'tbsp'),
			read(0.333, 'cup'),
			read(0.666, 'cup'),
			read(0.999, 'cup'),
			read(2, 'cup'),
			read(1.333, 'tsp')
		]).toEqual(['1½ tbsp', '⅓ cup', '⅔ cup', '1 cup', '2 cups', 'about 1¼ tsp']);
	});
	it('weighs in whole grams and counts what is counted', () => {
		expect([
			read(1333.3, 'g'),
			read(1.25, 'kg'),
			read(2, null),
			read(1.5, 'each'),
			read(3, 'clove'),
			read(2, 'tbsp', 3)
		]).toEqual(['1,333 g', '1.25 kg', '2', '1½', '3 cloves', '2–3 tbsp']);
	});
	it('never makes a small amount nothing', () => {
		expect([read(0.01, 'tsp'), read(0.05, 'cup')]).toEqual(['less than ⅛ tsp', '0.05 cup']);
	});
	it('says about when no spoon or cup holds just that', () => {
		expect([read(0.5625, 'tsp'), read(0.6, 'cup'), read(2.9, 'tsp')]).toEqual([
			'about ½ tsp',
			'about ⅔ cup',
			'about 3 tsp'
		]);
	});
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
	it('says what is left of a package by what it holds', () => {
		const head = { unit: 'head', each: { amount: 10, unit: 'clove' } };
		expect(totalText([batch(head)])).toBe('1 head');
		const used = batch({ ...head, quantity: 0.3, approximate: true });
		expect(totalText([used])).toBe('about 3 cloves');
		expect(totalText([batch(head), used])).toBe('1 head + about 3 cloves');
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
