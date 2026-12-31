import { expect, test } from 'vite-plus/test';
import { eatenText, energyBasis, nextSteps, rangeText } from './intake.js';
import { waterText } from './supplements/known.js';

test('a range is a range, and calories say what they rest on', () => {
	expect(rangeText({ low: 2000, high: 2650 }, 'kcal')).toBe('2,000–2,650 kcal');
	expect(energyBasis({ maintain: null, aim: null })).toBeNull();
	const aim = { low: 2000, high: 2650, reason: 'loseFat' as const, atFloor: false };
	const range = { low: 2300, high: 2950 };
	expect(
		energyBasis({
			maintain: {
				from: 'log',
				...range,
				wholeDays: 20,
				estimatedDays: 0,
				weighIns: 9,
				until: null
			},
			aim
		})
	).toMatch(/^By 20 whole days in your diary and 9 weigh-ins/);
	const before = {
		from: 'log' as const,
		...range,
		wholeDays: 20,
		estimatedDays: 6,
		weighIns: 9,
		until: '2031-03-04'
	};
	expect(energyBasis({ maintain: before, aim })).toContain('from before creatine added water');
	expect(energyBasis({ maintain: before, aim })).toContain('6 of those days are partly estimated');
	expect(energyBasis({ maintain: { from: 'body', ...range }, aim })).toMatch(/^A first guess/);
});

test('creatine says until when the scale tells little, and when it was only logged it says if', () => {
	const water = { from: '2031-03-05', until: '2031-04-02', sure: true };
	expect(waterText(water)).toMatch(
		/^You started creatine on Mar 5\. .*until Apr 2 your weight says little/
	);
	expect(waterText({ ...water, sure: false })).toMatch(
		/^You first logged creatine on Mar 5\. If you/
	);
	expect(nextSteps([{ need: 'water', until: '2031-04-16' }])[0].text).toContain('From Apr 16');
});

test('an estimate in a total is said, and so is a gap', () => {
	expect(eatenText({ estimated: 0, missing: 0 }, '316')).toBe('316');
	expect(eatenText({ estimated: 316, missing: 0 }, '316')).toBe('about 316');
	expect(eatenText({ estimated: 316, missing: 1 }, '316')).toBe('≥ about 316');
});

test('what is missing is said as what is left to do', () => {
	expect(nextSteps([{ need: 'weight' }, { need: 'wholeDays', have: 4, want: 10 }])).toEqual([
		{ text: 'One weigh-in.', link: { label: 'Log a weight', href: '/train/body' } },
		{ text: '6 more days with everything you ate in the diary.' }
	]);
});
