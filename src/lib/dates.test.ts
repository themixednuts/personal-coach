import { afterEach, describe, expect, it, vi } from 'vite-plus/test';
import {
	clockIn,
	clockTime,
	dayLabel,
	isCalendarDay,
	isoDay,
	plusDays,
	zoneFrom
} from './dates.js';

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
		expect(dayLabel('2026-12-23')).toBe('Wed, Dec 23'));
});

describe('a time kept where it happened', () => {
	const at = '2026-12-02T06:30:00.000Z';
	it('has the day and time of that place', () => {
		expect(clockTime(clockIn(at, 'America/Los_Angeles'))).toBe('22:30');
		expect(dayLabel(clockIn(at, 'America/Los_Angeles'))).toBe('Tue, Dec 1');
		expect(clockTime(clockIn(at, 'Europe/Berlin'))).toBe('07:30');
	});
	it('is shown as it was recorded, wherever the reader is', () => {
		try {
			for (const zone of ['Pacific/Kiritimati', 'Pacific/Pago_Pago']) {
				zoneFrom(() => zone);
				const recorded = '2026-12-01T22:30:00.000-08:00';
				expect([isoDay(recorded), dayLabel(recorded), clockTime(recorded)]).toEqual([
					'2026-12-01',
					'Tue, Dec 1',
					'22:30'
				]);
				expect(isoDay('2026-12-01T00:10:00.000+00:00')).toBe('2026-12-01');
			}
		} finally {
			zoneFrom(() => undefined);
		}
	});
	it('an ordinary moment follows the zone as it changes', () => {
		let zone = 'America/Chicago';
		zoneFrom(() => zone);
		try {
			expect([isoDay(at), clockTime(at)]).toEqual(['2026-12-02', '00:30']);
			zone = 'America/Los_Angeles';
			expect([isoDay(at), clockTime(at)]).toEqual(['2026-12-01', '22:30']);
		} finally {
			zoneFrom(() => undefined);
		}
	});
});

describe('in a browser far from home', () => {
	/** dates.ts as the browser loads it: the page names the coach's zone. */
	const from = (zone: string) => {
		vi.resetModules();
		vi.stubGlobal('document', { documentElement: { dataset: { zone } } });
		return import('./dates.js');
	};
	afterEach(() => vi.unstubAllGlobals());

	it('a moment has the day and time it has at home', async () => {
		const tokyo = await from('Asia/Tokyo');
		expect(tokyo.dayTime('2026-11-01T05:30:00Z')).toBe('Sun, Nov 1 · 14:30');
		const home = await from('America/New_York');
		expect(home.dayTime('2026-11-01T03:30:00Z')).toBe('Sat, Oct 31 · 23:30');
		expect(home.isoDay('2026-11-01T03:30:00Z')).toBe('2026-10-31');
		expect(home.shortDay('2026-11-01T03:30:00Z', '2026-11-02T03:30:00Z')).toBe('Sat 31');
	});

	it('the clocks changing move the time and never the day', async () => {
		const { clockTime, isoDay } = await from('America/New_York');
		const at = ['2026-11-01T05:30:00Z', '2026-11-01T06:30:00Z', '2026-11-02T04:59:00Z'];
		expect(at.map(clockTime)).toEqual(['01:30', '01:30', '23:59']);
		expect(new Set(at.map(isoDay))).toEqual(new Set(['2026-11-01']));
		expect(['2027-03-14T06:59:00Z', '2027-03-14T07:00:00Z'].map(clockTime)).toEqual([
			'01:59',
			'03:00'
		]);
	});

	it.each(['Pacific/Kiritimati', 'Pacific/Pago_Pago'])(
		'a calendar day is itself in %s',
		async (zone) => {
			const { dayLabel, isoDay } = await from(zone);
			expect([dayLabel('2026-12-23'), isoDay('2026-12-23')]).toEqual(['Wed, Dec 23', '2026-12-23']);
		}
	);

	it('a time with no zone is shown as written: a workout done on a trip keeps the clock there', async () => {
		const { clockTime, dayLabel } = await from('Pacific/Kiritimati');
		const at = '2026-12-01T22:30:00';
		expect([dayLabel(at), clockTime(at)]).toEqual(['Tue, Dec 1', '22:30']);
	});
});
