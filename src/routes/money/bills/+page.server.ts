import { runLoad } from '#lib/server/effect/sveltekit.js';
import { segment } from '#lib/server/effect/http.js';
import { budgetRead, budgetWrite } from '#lib/server/money/api.js';
import { Accounts, frequencies, MonthPlan, Scheduled } from '#lib/server/money/contracts.js';
import {
	field,
	invalid,
	isDay,
	keyOf,
	revisionOf,
	signedAmount,
	writeForm
} from '#lib/server/money/forms.js';
import { requestIds, withBudget } from '#lib/server/money/view.js';
import type { Actions, PageServerLoad } from './$types.js';

/** Today plus `days`, as `YYYY-MM-DD` (calendar arithmetic in UTC, so no zone shift). */
const plusDays = (day: string, days: number) => {
	const date = new Date(`${day}T00:00:00Z`);
	date.setUTCDate(date.getUTCDate() + days);
	return date.toISOString().slice(0, 10);
};

/**
 * Money › Bills: scheduled transactions from the budget with every occurrence due through the
 * next five weeks. Enter one now, skip it, end the schedule, or add a bill.
 */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	const today = new Intl.DateTimeFormat('sv-SE').format(new Date());
	const view = await runLoad(
		event,
		withBudget(() => ({
			bills: budgetRead(`scheduled-transactions?throughDate=${plusDays(today, 35)}`, Scheduled),
			accounts: budgetRead('accounts', Accounts),
			plan: budgetRead('months/current', MonthPlan)
		}))
	);
	return { view, today, requestIds: requestIds('add', 'enter', 'skip', 'end') };
};

const occurrence = (data: FormData) => {
	const day = field(data, 'occurrenceDate');
	return isDay(day) ? day : null;
};

export const actions: Actions = {
	/** Enters one occurrence as a real transaction (dated today unless the owner chose a day). */
	enter: async (event) => {
		const data = await event.request.formData();
		const id = field(data, 'id');
		const day = occurrence(data);
		if (!id || !day) return invalid(`bill:${id}`, 'Reload and try again.');
		return writeForm(
			event,
			`bill:${id}`,
			budgetWrite('POST', `scheduled-transactions/${segment(id)}/materialize`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: { occurrenceDate: day }
			}),
			{ data, done: 'Entered.', back: '/money/bills' }
		);
	},

	skip: async (event) => {
		const data = await event.request.formData();
		const id = field(data, 'id');
		const day = occurrence(data);
		if (!id || !day) return invalid(`bill:${id}`, 'Reload and try again.');
		return writeForm(
			event,
			`bill:${id}`,
			budgetWrite('POST', `scheduled-transactions/${segment(id)}/skip`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: { occurrenceDate: day }
			}),
			{ data, done: 'Skipped.', back: '/money/bills' }
		);
	},

	/** Ends the schedule; past transactions stay. */
	end: async (event) => {
		const data = await event.request.formData();
		const id = field(data, 'id');
		return writeForm(
			event,
			`bill:${id}`,
			budgetWrite('DELETE', `scheduled-transactions/${segment(id)}`, {
				requestId: keyOf(data),
				revision: revisionOf(data)
			}),
			{ data, done: 'Bill ended.', back: '/money/bills' }
		);
	},

	/** A new bill (scheduled transaction), against the budget's revision. */
	add: async (event) => {
		const data = await event.request.formData();
		const accountId = field(data, 'accountId');
		const payee = field(data, 'payee').slice(0, 100);
		const amount = signedAmount(data, 'amount');
		const next = field(data, 'nextOccurrenceDate');
		const frequency = field(data, 'frequency');
		const where = field(data, 'category');
		const interval = Number(field(data, 'interval') || '1');
		if (!accountId) return invalid('add', 'Choose an account.');
		if (!payee) return invalid('add', 'Enter a payee.');
		if (amount === null || amount === 0) return invalid('add', 'Enter an amount like 95.00.');
		if (!isDay(next)) return invalid('add', 'Choose the next date.');
		if (!(frequencies as readonly string[]).includes(frequency))
			return invalid('add', 'Choose how often.');
		if (!Number.isInteger(interval) || interval < 1 || interval > 99)
			return invalid('add', 'Repeat every 1 to 99.');
		const category =
			where === 'rta'
				? { categoryKind: 'ready-to-assign' }
				: where.startsWith('category:')
					? { categoryKind: 'category', categoryId: where.slice(9) }
					: null;
		if (!category) return invalid('add', 'Choose a category.');
		return writeForm(
			event,
			'add',
			budgetWrite('POST', 'scheduled-transactions', {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: {
					accountId,
					nextOccurrenceDate: next,
					payee,
					...category,
					amountMilliunits: amount,
					frequency,
					...(frequency === 'once' ? {} : { interval })
				}
			}),
			{ data, done: 'Bill added.', back: '/money/bills' }
		);
	}
};
