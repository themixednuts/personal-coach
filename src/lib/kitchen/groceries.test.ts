import { describe, expect, test } from 'vite-plus/test';
import { buyText, byAisle, costLines, needsText, purchaseText } from './groceries.js';

const each = (quantity: number, unit: string) => ({ quantity, unit });

describe('groceries', () => {
	test('what a cook measures out is never an amount to buy', () => {
		expect(buyText(each(2, 'tbsp'))).toBeNull();
		expect(needsText(each(2, 'tbsp'))).toBe('needs 2 tbsp');
		expect(buyText(each(4500, 'g'))).toBe('4.5 kg');
		expect(needsText(each(4500, 'g'))).toBeNull();
		expect(buyText({ quantity: null, unit: null })).toBeNull();
	});

	test('nobody buys half a pepper', () => {
		expect(buyText(each(0.5, 'each'))).toBe('1');
		expect(buyText(each(2.25, 'can'))).toBe('3 cans');
		expect(buyText(each(1.5, 'lb'))).toBe('1.5 lb');
	});

	test('aisles come in the order of a store, and empty ones not at all', () => {
		const lines = [{ aisle: 'frozen' as const }, { aisle: 'produce' as const }];
		expect(byAisle(lines).map((group) => group.aisle)).toEqual(['produce', 'frozen']);
	});

	test('a price says when it was paid, and none is no price', () => {
		const pack = { packages: 2, package: each(3, 'lb'), approximate: false };
		expect(purchaseText({ ...pack, cents: 1794, paidOn: '2026-12-01' })).toBe(
			'Buy 2 × 3 lb · $17.94, paid Dec 1'
		);
		expect(purchaseText({ ...pack, cents: null, paidOn: null })).toBe('Buy 2 × 3 lb');
	});

	test('the cost says what it leaves out, and only fits when all of it is known', () => {
		const cost = { knownCents: 3000, priced: 4, unpriced: 2, oldest: '2026-12-01' };
		expect(costLines({ cost, budgetLeftCents: 5000 })).toEqual([
			'$30.00 for 4 of 6. The other 2 have no price yet.',
			'$50.00 left for groceries this month, before the unpriced ones.'
		]);
		const whole = { ...cost, unpriced: 0 };
		expect(costLines({ cost: whole, budgetLeftCents: 5000 })[1]).toMatch(/^Fits/);
		expect(costLines({ cost: whole, budgetLeftCents: 2000 })[1]).toMatch(/^More than/);
		expect(costLines({ cost: whole, budgetLeftCents: null })).toHaveLength(1);
		const unknown = { knownCents: null, priced: 0, unpriced: 6, oldest: null };
		expect(costLines({ cost: unknown, budgetLeftCents: 5000 })).toEqual([
			'Prices are unknown until you add what you paid.'
		]);
	});
});
