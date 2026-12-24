import { describe, expect, it } from 'vite-plus/test';
import { billsText, billsThrough, incomeThrough } from './bills.js';

const row = (amountMilliunits: number, dueOccurrenceDates: string[], status = 'active') => ({
	amountMilliunits,
	dueOccurrenceDates,
	status
});
const rows = [
	row(-95_000, ['2026-12-20', '2026-12-27']),
	row(-24_200, ['2026-12-23']),
	row(1_600_000, ['2026-12-23']),
	row(-10_000, ['2026-12-23'], 'ended'),
	row(-10_000, ['2027-01-01'])
];

describe('bills due', () => {
	it('counts every occurrence up to the day, and only bills', () => {
		expect(billsThrough(rows, '2026-12-23')).toEqual({ count: 2, milliunits: 119_200 });
		expect(billsThrough(rows, '2026-12-30')).toEqual({ count: 3, milliunits: 214_200 });
	});
	it('keeps a pay day apart from the bills due with it', () => {
		expect(incomeThrough(rows, '2026-12-23')).toEqual({ count: 1, milliunits: 1_600_000 });
	});
	it('is nothing when nothing is scheduled', () => {
		expect(billsThrough([], '2026-12-23')).toEqual({ count: 0, milliunits: 0 });
	});
});

describe("Today's Bills due", () => {
	const through = '2026-12-30';
	const now = (due: number, soon: number) => ({
		due: { count: due, milliunits: due * 50_000 },
		soon: { count: soon, milliunits: soon * 50_000 },
		through,
		currency: 'USD'
	});
	it('says what is due now apart from the rest of the week', () => {
		expect(billsText(now(1, 3))).toEqual({
			value: '$150.00',
			note: '1 due now · 3 by Wed, Dec 30',
			hot: true,
			known: true
		});
		expect(billsText(now(0, 1))).toMatchObject({ note: '1 by Wed, Dec 30', hot: false });
	});
	it('never shows a zero: no bills and no answer are different words', () => {
		expect(billsText(now(0, 0))).toMatchObject({ value: 'None', known: false });
		expect(billsText(null)).toMatchObject({ value: 'Unknown', known: false });
	});
});
