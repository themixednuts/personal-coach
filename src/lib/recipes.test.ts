import { expect, test } from 'vite-plus/test';
import sparse from '../../crates/coach-server/tests/fixtures/contracts/cooking-recipe-sparse.json';
import {
	cookedPortion,
	macroFitText,
	shareText,
	wholeDishText,
	type Nutrition
} from './recipes.js';

const nothing = sparse.nutrition as Nutrition;
const estimate = { kcal: 1200, proteinG: 60, portions: 2 };
const cook = { nutrition: nothing, estimate };

test('what a cook logs is said before it is saved, and as an estimate when it is one', () => {
	const plain = cookedPortion(cook, '1')!;
	expect(plain.about).toBe(true);
	expect(plain.text).toMatch(/^1 serving: about 600 kcal, about 30 g protein\. An estimate/);
	expect(cookedPortion(cook, '0,5')!.text).toContain('about 300 kcal');
	const half = { ...cook, estimate: { ...estimate, kcal: null } };
	expect(cookedPortion(half, '1')!.text).toContain('calories not known, about 30 g protein');
	expect(cookedPortion({ ...cook, estimate: null }, '1')).toBeNull();
});

test('of a dish nobody says the servings of, only all of it is told', () => {
	expect(cookedPortion({ ...cook, estimate: { ...estimate, portions: null } }, '1')).toBeNull();
	expect(wholeDishText({ kcal: 1900, proteinG: 120 })).toBe(
		'About 1,900 kcal and 120 g protein in the whole dish'
	);
	expect(wholeDishText({ kcal: null, proteinG: 120 })).toBe(
		'About 120 g protein in the whole dish'
	);
	expect(wholeDishText({ kcal: null, proteinG: null })).toBeNull();
	expect([1, 0.5, 0.333, 1 / 3, 0.25, 0.4].map(shareText)).toEqual([
		'All',
		'Half',
		'A third',
		'A third',
		'A quarter',
		'40%'
	]);
});

test('a number from a label or a database has no about', () => {
	const per = { ...nothing.computed.wholeRecipe, kcal: 500, proteinG: 40 };
	const known = { ...nothing, basis: 'computed' as const, label: 'From USDA', perServing: per };
	expect(cookedPortion({ nutrition: known, estimate: null }, '2')).toEqual({
		about: false,
		text: '2 servings: 1,000 kcal, 80 g protein. From USDA.'
	});
	const page = { ...known, basis: 'page' as const };
	expect(cookedPortion({ nutrition: page, estimate: null }, '1')!.text).toContain('about 500 kcal');
	const fit = { kcal: 500, proteinG: 40, fit: null };
	expect(macroFitText({ ...fit, basis: 'computed' })).toBe('500 kcal, 40 g protein per serving');
	expect(macroFitText({ ...fit, basis: 'estimated' })).toBe(
		'about 500 kcal, about 40 g protein per serving'
	);
});
