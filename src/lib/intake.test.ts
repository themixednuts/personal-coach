import { expect, test } from 'vite-plus/test';
import { energyBasis, nextSteps, rangeText } from './intake.js';

test('a range is a range, and calories say what they rest on', () => {
	expect(rangeText({ low: 2000, high: 2650 }, 'kcal')).toBe('2,000–2,650 kcal');
	expect(energyBasis({ maintain: null, aim: null })).toBeNull();
	const aim = { low: 2000, high: 2650, reason: 'loseFat' as const, atFloor: false };
	const range = { low: 2300, high: 2950 };
	expect(
		energyBasis({ maintain: { from: 'log', ...range, wholeDays: 20, weighIns: 9 }, aim })
	).toMatch(/^By 20 whole days in your diary and 9 weigh-ins/);
	expect(energyBasis({ maintain: { from: 'body', ...range }, aim })).toMatch(/^A first guess/);
});

test('what is missing is said as what is left to do', () => {
	expect(nextSteps([{ need: 'weight' }, { need: 'wholeDays', have: 4, want: 10 }])).toEqual([
		{ text: 'One weigh-in.', link: { label: 'Log a weight', href: '/train/body' } },
		{ text: '6 more days with everything you ate in the diary.' }
	]);
});
