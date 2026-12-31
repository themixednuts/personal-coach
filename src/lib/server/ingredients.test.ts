import { describe, expect, test } from 'vite-plus/test';
import type { LibrarySource } from './contracts/food.js';
import { foodList } from './ingredients.js';

const source = (id: string, more: Partial<LibrarySource> = {}) =>
	({
		id,
		status: null,
		phase: null,
		itemCount: 0,
		megabytes: 1,
		done: null,
		total: null,
		...more
	}) as LibrarySource;

describe('the USDA food list', () => {
	const small = source('fdcFoundation', { megabytes: 0.7 });
	const large = source('fdcSrLegacy', { megabytes: 13.5 });

	test('says how much there is to get, and other sources have no part in it', () => {
		expect(foodList([small, large, source('themealdb', { megabytes: 90 })])).toMatchObject({
			running: false,
			failed: false,
			megabytes: 14
		});
	});

	test('is not offered once it is here', () => {
		const here = { status: 'succeeded', itemCount: 400 } as const;
		expect(foodList([source('fdcFoundation', here), source('fdcSrLegacy', here)])).toBeNull();
	});

	test('counts foods only while foods are read', () => {
		const running = { status: 'running', phase: 'foods', done: 2000, total: 7793 } as const;
		const list = foodList([small, source('fdcSrLegacy', { ...running })]);
		expect(list).toMatchObject({ running: true, done: 2000, total: 7793 });
		expect(foodList([small, large])).toMatchObject({ done: 0, total: null });
	});

	test('a failed try is said', () => {
		expect(foodList([small, source('fdcSrLegacy', { status: 'failed' })])?.failed).toBe(true);
	});
});
