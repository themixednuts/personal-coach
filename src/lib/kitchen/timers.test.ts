import { describe, expect, it } from 'vite-plus/test';
import { clock, duration, stated } from './timers.svelte.js';

describe('cook timers in words', () => {
	it('says a time the way a recipe does', () => {
		expect([30, 60, 90, 240, 3600, 4800].map(duration)).toEqual([
			'30 sec',
			'1 min',
			'1 min 30 sec',
			'4 min',
			'1 h',
			'1 h 20 min'
		]);
	});

	it('keeps both ends of a range', () => {
		const range = (seconds: number, maxSeconds: number) =>
			stated({ label: null, seconds, maxSeconds });
		expect(range(480, 600)).toBe('8–10 min');
		expect(range(30, 60)).toBe('30 sec to 1 min');
		expect(range(3000, 3600)).toBe('50 min to 1 h');
		expect(range(5400, 7200)).toBe('1 h 30 min to 2 h');
		expect(range(4200, 4800)).toBe('1 h 10 min to 1 h 20 min');
	});

	it('counts down in hours only when it has to', () => {
		expect([0, 9, 1499, 4800].map(clock)).toEqual(['0:00', '0:09', '24:59', '1:20:00']);
	});
});
