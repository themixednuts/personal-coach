import { render } from 'svelte/server';
import { expect, it } from 'vite-plus/test';
import AgainRow from './AgainRow.svelte';
import FoodFields from './FoodFields.svelte';
import { isUnknown, matching, portionText, shortFacts } from './log.js';

const food = (name: string, more = {}) => ({
	name,
	portion: '',
	source: 'estimate' as const,
	calories: null as number | null,
	proteinG: null as number | null,
	carbsG: null as number | null,
	fatG: null as number | null,
	times: 1,
	usualNow: false,
	ofDish: null,
	...more
});
const text = (html: string) =>
	html
		.replace(/<!--.*?-->/gs, '')
		.replace(/<[^>]+>/g, ' ')
		.replace(/\s+/g, ' ')
		.trim();

it('finds a food by any of its words, without its accents', () => {
	const foods = [food('Café con leche'), food('Chicken, rice and beans'), food('Rice pudding')];
	const names = (typed: string) => matching(foods, typed).map((one) => one.name);
	expect(names('cafe')).toEqual(['Café con leche']);
	expect(names('beans ri')).toEqual(['Chicken, rice and beans']);
	expect(names(' RICE ')).toEqual(['Chicken, rice and beans', 'Rice pudding']);
	expect(names('ramen')).toEqual([]);
	expect(names('')).toHaveLength(3);
});

it('says only what is known, and never zero for unknown', () => {
	expect(shortFacts(food('Soup'))).toBe('');
	expect(shortFacts(food('Soup', { calories: 1200 }))).toBe('about 1,200 kcal');
	const bar = { source: 'packageLabel', calories: 200, proteinG: 20 };
	expect(shortFacts(food('Bar', bar))).toBe('200 kcal · 20 g protein');
	expect(shortFacts(food('Water', { calories: 0, proteinG: 0 }))).toBe('0 kcal · 0 g protein');
	expect(isUnknown(food('Soup'))).toBe(true);
	expect(portionText('1')).toBe('');
	expect(portionText('1/2')).toBe('1/2');
	expect(isUnknown(food('Water', { calories: 0 }))).toBe(false);
});

it('logs an unknown amount again as unknown, and hides numbers when they are off', () => {
	const soup = food('Soup', { calories: 300, portion: '1 bowl' });
	const { body } = render(AgainRow, { props: { food: soup, numbers: false } });
	expect(text(body)).toBe('Soup 1 bowl Log');
	expect(body).toMatch(/name="calories" value="300"/);
	expect(body).toMatch(/name="proteinG"( value="")?/);
	expect(body).not.toMatch(/name="proteinG" value="0"/);
	expect(text(render(AgainRow, { props: { food: soup, numbers: true } }).body)).toContain(
		'300 kcal'
	);
});

it('logs something new by its name alone', () => {
	const { body } = render(AgainRow, { props: { food: food('Pad thai') } });
	expect(text(body)).toBe('Pad thai Log');
	expect(body).toMatch(/name="name" value="Pad thai"/);
	expect(body).not.toMatch(/value="0"/);
});

it('needs only a name', () => {
	const { body } = render(FoodFields, { props: { values: { name: 'Burrito' } } });
	const field = (name: string) =>
		new RegExp(`<input[^>]*name="${name}"[^>]*>`).exec(body)?.[0] ?? '';
	expect(field('name')).toContain('required');
	expect(field('portion')).not.toContain('required');
	expect(field('calories')).not.toContain('required');
});
