import { describe, expect, test } from 'vite-plus/test';
import {
	buyText,
	byAisle,
	costLines,
	madeText,
	needsText,
	shopText,
	sizesNote,
	takesText
} from './groceries.js';

const each = (quantity: number, unit: string) => ({ quantity, unit });

describe('groceries', () => {
	const holding = (unit: string, holds: number, holdsUnit: string, packages = 1) => ({
		packages,
		package: each(1, unit),
		holds: each(holds, holdsUnit),
		source: 'USDA FoodData Central 1',
		approximate: false,
		cents: null,
		paidOn: null
	});

	test('what a cook measures out is never an amount to buy', () => {
		expect(buyText(each(2, 'tbsp'))).toBeNull();
		expect(needsText(each(2, 'tbsp'))).toBe('needs 2 tbsp');
		expect(needsText(each(4500, 'g'))).toBeNull();
		expect(buyText({ quantity: null, unit: null })).toBeNull();
	});

	test('how much is made is said in portions, and what goes in the freezer', () => {
		const made = { scale: 1, part: null, portions: 4, freeze: 0 };
		expect(madeText(made)).toBe('4 portions');
		expect(madeText({ ...made, part: 'half', portions: 2 })).toBe('Half the recipe, 2 portions');
		expect(madeText({ ...made, part: 'a third', portions: 1 })).toBe(
			'A third of the recipe, 1 portion'
		);
		expect(madeText({ ...made, portions: 8, freeze: 4 })).toBe('8 portions, 4 to freeze');
		// Nobody said how many it feeds.
		expect(madeText({ ...made, part: 'half', portions: null })).toBe('Half the recipe');
		expect(madeText({ ...made, portions: null })).toBeNull();
	});

	test('weights and volumes are in ounces and pounds, never less than needed', () => {
		expect(buyText(each(380, 'g'))).toBe('14 oz');
		expect(buyText(each(4500, 'g'))).toBe('10 lb');
		expect(buyText(each(1.5, 'lb'))).toBe('1.5 lb');
		expect(buyText(each(907.2, 'g'))).toBe('2 lb');
		expect(buyText(each(200, 'ml'))).toBe('7 fl oz');
		expect(buyText(each(500, 'g'), true), 'typed by the owner').toBe('500 g');
	});

	test('nobody buys half a pepper, and thighs are thighs once', () => {
		expect(buyText(each(0.5, 'each'))).toBe('1');
		expect(buyText(each(2.25, 'can'))).toBe('3 cans');
		expect(buyText({ ...each(8, 'thigh'), name: 'Bone-in chicken thighs' })).toBe('8');
	});

	test('what one picks up comes first, and what the recipes need of it is beside it', () => {
		const say = (
			name: string,
			quantity: number,
			unit: string,
			purchase: ReturnType<typeof holding>
		) => {
			const { pick, needs } = shopText({ name, quantity, unit, purchase });
			return `${pick}: ${needs}`;
		};
		const about = { approximate: true };
		expect(say('Chickpeas, drained', 240, 'g', { ...holding('can', 8.9, 'oz'), ...about })).toBe(
			'1 can: needs 8.5 of about 8.9 oz'
		);
		expect(say('Chicken stock', 415, 'ml', holding('carton', 32, 'fl oz'))).toBe(
			'1 carton: needs 14 of 32 fl oz'
		);
		expect(say('Garlic', 7, 'clove', { ...holding('head', 10, 'clove'), ...about })).toBe(
			'1 head: needs 7 of about 10 cloves'
		);
		expect(say('Crushed tomatoes', 800, 'g', holding('can', 15, 'oz', 2))).toBe(
			'2 cans: needs 28.2 oz, 15 oz each'
		);
		expect(say('Eggs', 4, 'each', holding('carton', 12, 'each'))).toBe('1 carton: needs 4 of 12');
	});

	test('a size nobody bought says who states it', () => {
		const garlic = {
			purchase: { ...holding('head', 10, 'clove'), source: 'Food Network Kitchen' }
		};
		const bought = { purchase: { ...holding('can', 400, 'g'), source: null } };
		expect(sizesNote([bought, { purchase: null }])).toBeNull();
		expect(sizesNote([garlic, { purchase: holding('can', 15, 'oz') }, bought])).toContain(
			'(USDA, Food Network Kitchen)'
		);
	});

	test('aisles come in the order of a store, and empty ones not at all', () => {
		const lines = [{ aisle: 'frozen' as const }, { aisle: 'produce' as const }];
		expect(byAisle(lines).map((group) => group.aisle)).toEqual(['produce', 'frozen']);
	});

	test('what a dish takes most of reads in US weights', () => {
		const takes = [
			{ name: 'beef', amount: each(1, 'kg') },
			{ name: 'potatoes', amount: each(400, 'g') }
		];
		expect(takesText(takes)).toBe('2.2 lb beef and 14.1 oz potatoes');
	});

	test('a price says when it was paid, and none is no price', () => {
		const pack = {
			packages: 2,
			package: each(3, 'lb'),
			holds: null,
			source: null,
			approximate: false
		};
		const say = (paid: { cents: number | null; paidOn: string | null }) =>
			shopText({ name: 'Rice', ...each(4, 'lb'), purchase: { ...pack, ...paid } });
		expect(say({ cents: 1794, paidOn: '2026-12-01' })).toEqual({
			pick: '2 × 3 lb',
			needs: 'needs 4 lb',
			paid: '$17.94, paid Dec 1'
		});
		expect(say({ cents: null, paidOn: null }).paid).toBeNull();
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
