/** What the budget's scheduled transactions add up to: the bills to pay, and the money expected. */

import { dateLabel } from '#lib/dates.js';
import { money } from '#lib/money.js';

export type ScheduledAmount = {
	status: string;
	amountMilliunits: number;
	/** Every occurrence not entered yet, oldest first. */
	dueOccurrenceDates: readonly string[];
};

export type Sum = { count: number; milliunits: number };

/** Occurrences on or before `through`; `milliunits` is positive both ways. */
function sum(rows: readonly ScheduledAmount[], through: string, direction: 1 | -1): Sum {
	const total = { count: 0, milliunits: 0 };
	for (const row of rows) {
		if (row.status !== 'active' || Math.sign(row.amountMilliunits) !== direction) continue;
		const times = row.dueOccurrenceDates.filter((day) => day <= through).length;
		total.count += times;
		total.milliunits += times * Math.abs(row.amountMilliunits);
	}
	return total;
}

/** Bills to pay. Money coming in never makes them smaller. */
export const billsThrough = (rows: readonly ScheduledAmount[], through: string) =>
	sum(rows, through, -1);

/** Scheduled money in, like a pay day. */
export const incomeThrough = (rows: readonly ScheduledAmount[], through: string) =>
	sum(rows, through, 1);

export type BillsNow = { due: Sum; soon: Sum; through: string; currency: string };

/** Today's card: the bills of the next week, saying apart what's due by now. */
export function billsText(bills: BillsNow | null) {
	if (!bills) return { value: 'Unknown', note: "Your budget didn't answer", known: false };
	const { due, soon, through, currency } = bills;
	if (!soon.count) return { value: 'None', note: 'in the next 7 days', known: false };
	const all = `${soon.count} by ${dateLabel(through)}`;
	return {
		value: money(soon.milliunits, { currency }),
		note: due.count ? `${due.count} due now · ${all}` : all,
		hot: due.count > 0,
		known: true
	};
}
