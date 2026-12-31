import { expect, test } from 'vite-plus/test';
import { sleepText } from './sleep.js';

const time = (middle: string) => ({ early: middle, middle, late: middle, steady: 'time' as const });
const none = { source: null, asleep: null, awake: null, learned: null, nights: 0 };

test('the usual sleep says where it comes from, and a range stays a range', () => {
	expect(sleepText(none)).toBeNull();
	expect(sleepText({ ...none, nights: 1 })).toBe('1 night from Apple Health so far');
	expect(sleepText({ ...none, source: 'off' })).toBe('Not used');
	const said = { ...none, source: 'owner' as const, asleep: '03:00', awake: '11:00' };
	expect(sleepText(said)).toBe('Asleep 03:00, up 11:00');
	const asleep = { early: '02:30', middle: '03:10', late: '04:00', steady: 'range' as const };
	const learned = { asleep, awake: time('11:00'), nights: 12 };
	expect(sleepText({ ...none, source: 'appleHealth', learned })).toBe(
		'Asleep 02:30 to 04:00, up 11:00, from Apple Health'
	);
	const varies = { ...asleep, steady: 'varies' as const };
	const shifts = { asleep: varies, awake: varies, nights: 12 };
	expect(sleepText({ ...none, source: 'appleHealth', learned: shifts })).toBe(
		'Varies, from Apple Health'
	);
});
