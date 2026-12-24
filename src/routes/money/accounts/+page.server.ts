import { Effect } from 'effect';
import { isoDay } from '#lib/dates.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { segment } from '#lib/server/effect/http.js';
import { budgetRead, budgetWrite } from '#lib/server/money/api.js';
import { accountKinds, Accounts, MonthPlan, Transactions } from '#lib/server/money/contracts.js';
import { field, invalid, isDay, keyOf, revisionOf, writeForm } from '#lib/server/money/forms.js';
import { requestIds, withBudget } from '#lib/server/money/view.js';
import { toMilliunits } from '#lib/money.js';
import type { Actions, PageServerLoad } from './$types.js';

/**
 * Money › Accounts: every account with its working, cleared and uncleared balance and its bank
 * feed's health, live from the budget. `?category=` lists that category's transactions across
 * accounts (split lines filed under it count, with their share).
 */
export const load: PageServerLoad = async (event) => {
	const { url, setHeaders } = event;
	setHeaders({ 'cache-control': 'private, no-store' });
	const category = url.searchParams.get('category');
	const view = await runLoad(
		event,
		withBudget(() => ({
			accounts: budgetRead('accounts', Accounts),
			plan: budgetRead('months/current', MonthPlan),
			...(category
				? {
						transactions: budgetRead(
							`transactions?categoryId=${segment(category)}&pageSize=50`,
							Transactions
						)
					}
				: {
						transactions: Effect.succeed({
							kind: 'live' as const,
							data: null,
							revision: null,
							fetchedAt: null,
							source: null
						})
					})
		}))
	);
	const categoryName = category
		? (view.data?.plan.groups.flatMap((g) => g.categories).find((c) => c.id === category)?.name ??
			null)
		: null;
	return {
		view,
		category: category ? { id: category, name: categoryName } : null,
		today: isoDay(Date.now()),
		requestIds: requestIds('account')
	};
};

export const actions: Actions = {
	/** A new account with its opening balance (a credit account gets its payment category). */
	addAccount: async (event) => {
		const data = await event.request.formData();
		const name = field(data, 'name').slice(0, 80);
		const kind = field(data, 'kind');
		const date = field(data, 'date');
		const opening = toMilliunits(field(data, 'openingBalance') || '0');
		if (!name) return invalid('account', 'Name the account.');
		if (!(accountKinds as readonly string[]).includes(kind))
			return invalid('account', 'Choose an account type.');
		if (opening === null)
			return invalid('account', 'Enter the balance like 1250.00 (a minus for card debt).');
		if (!isDay(date)) return invalid('account', 'Choose the date of that balance.');
		return writeForm(
			event,
			'account',
			budgetWrite('POST', 'accounts', {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: { name, kind, openingBalanceMilliunits: opening, openingBalanceDate: date }
			}),
			{ data, done: 'Account added.', back: '/money/accounts' }
		);
	}
};
