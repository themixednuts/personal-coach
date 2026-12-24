import { describe, expect, it } from 'vite-plus/test';
import { dateLabel, isCalendarDay, plusDays } from './dates.js';

describe('calendar days', () => {
	it.each([
		['2026-12-31', 1, '2027-01-01'],
		['2028-02-28', 1, '2028-02-29'],
		['2028-02-29', 1, '2028-03-01'],
		['2027-02-28', 1, '2027-03-01'],
		// Clocks change on these days in the US.
		['2027-03-13', 2, '2027-03-15'],
		['2026-10-31', 2, '2026-11-02'],
		['2026-03-01', -1, '2026-02-28']
	])('%s plus %i is %s', (day, days, expected) => expect(plusDays(day, days)).toBe(expected));
	it.each([
		['2028-02-29', true],
		['2026-02-29', false],
		['2026-02-30', false],
		['0001-01-01', false],
		['9999-12-30', false],
		['nonsense', false]
	])('%s is a day this app can show: %s', (day, ok) => expect(isCalendarDay(day)).toBe(ok));
	it('is written as that same day in any time zone', () =>
		expect(dateLabel('2026-12-23')).toBe('Wed, Dec 23'));
});
