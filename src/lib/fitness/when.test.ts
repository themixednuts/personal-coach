import { describe, expect, it } from 'vite-plus/test';
import { clockTime, dayLabel } from '#lib/dates.js';
import { clockIn } from './when.js';

describe('clockIn', () => {
	const at = '2026-12-02T06:30:00.000Z';
	it('keeps the day and time of the place', () => {
		expect(clockTime(clockIn(at, 'America/Los_Angeles'))).toBe('22:30');
		expect(dayLabel(clockIn(at, 'America/Los_Angeles'))).toBe('Tue, Dec 1');
		expect(clockTime(clockIn(at, 'Europe/Berlin'))).toBe('07:30');
	});
	it('leaves a time without a known zone alone', () => {
		expect(clockIn(at, undefined)).toBe(at);
	});
});
