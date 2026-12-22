import { error } from '@sveltejs/kit';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { budgetRead } from '#lib/server/money/api.js';
import {
	AgeOfMoney,
	IncomeExpense,
	NetWorth,
	SpendingReport
} from '#lib/server/money/contracts.js';
import { isMonth } from '#lib/server/money/forms.js';
import { withBudget } from '#lib/server/money/view.js';
import type { PageServerLoad } from './$types.js';

/** Money › Reports: the budget's own reports (read-only): spending, income vs spending, net worth, age of money. */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	const month = event.url.searchParams.get('month');
	if (month && !isMonth(month)) error(404, 'Month not found.');
	const at = month ? `&month=${month}` : '';
	const view = await runLoad(
		event,
		withBudget(() => ({
			spending: budgetRead(`reports/spending?months=6${at}`, SpendingReport),
			incomeExpense: budgetRead(`reports/income-expense?months=6${at}`, IncomeExpense),
			netWorth: budgetRead('reports/net-worth?months=12', NetWorth),
			age: budgetRead('reports/age-of-money', AgeOfMoney)
		}))
	);
	return { view };
};
