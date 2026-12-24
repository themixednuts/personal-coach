import { expect, it } from 'vite-plus/test';
import { parseOpened, withOpened } from './opened.js';

it('adds a lesson once, newest last', () => {
	expect(withOpened(undefined, 'sear')).toBe('sear');
	expect(withOpened('sear.dice', 'sear')).toBe('dice.sear');
});

it('drops anything that is not an id', () => {
	expect(parseOpened('sear..<b>.Dice.simmer.sear')).toEqual(['sear', 'simmer']);
});

it('stays small enough for a cookie', () => {
	const id = (i: number) => `lesson${String.fromCharCode(97 + (i % 26), 97 + Math.floor(i / 26))}`;
	const all = Array.from({ length: 200 }, (_, i) => id(i)).reduce(withOpened, '');
	expect(parseOpened(all)).toHaveLength(60);
});
