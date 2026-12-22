import { runLoad } from '#lib/server/effect/sveltekit.js';
import { segment } from '#lib/server/effect/http.js';
import { budgetRead, budgetWrite } from '#lib/server/money/api.js';
import { Accounts, BankFeeds, BankItems } from '#lib/server/money/contracts.js';
import { field, invalid, keyOf, revisionOf, writeForm } from '#lib/server/money/forms.js';
import { requestIds, withBudget } from '#lib/server/money/view.js';
import type { Actions, PageServerLoad } from './$types.js';

/**
 * Money › Bank: each bank feed's health and the imported items waiting for review, with the
 * budget's own match candidates. Adding, relinking or removing a bank happens only in the
 * budget (`manageUrl`).
 */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	const attention = event.url.searchParams.get('show') === 'all' ? 'all' : 'review';
	const view = await runLoad(
		event,
		withBudget(() => ({
			items: budgetRead(`bank-items?attention=${attention}`, BankItems),
			feeds: budgetRead('bank-feeds', BankFeeds),
			accounts: budgetRead('accounts', Accounts)
		}))
	);
	return { view, attention, requestIds: requestIds('match', 'unmatch') };
};

export const actions: Actions = {
	/** Matches an imported item to an existing transaction (one of the budget's candidates). */
	match: async (event) => {
		const data = await event.request.formData();
		const itemId = field(data, 'itemId');
		const transactionId = field(data, 'transactionId');
		if (!itemId || !transactionId)
			return invalid(`item:${itemId}`, 'Choose a transaction to match.');
		return writeForm(
			event,
			`item:${itemId}`,
			budgetWrite('POST', `bank-items/${segment(itemId)}/match`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: { transactionId }
			}),
			{ data, done: 'Matched.', back: '/money/bank' }
		);
	},

	/** Undoes a match; the item comes back for review. */
	unmatch: async (event) => {
		const data = await event.request.formData();
		const itemId = field(data, 'itemId');
		if (!itemId) return invalid('item:', 'Reload and try again.');
		return writeForm(
			event,
			`item:${itemId}`,
			budgetWrite('POST', `bank-items/${segment(itemId)}/unmatch`, {
				requestId: keyOf(data),
				revision: revisionOf(data)
			}),
			{ data, done: 'Unmatched.', back: '/money/bank' }
		);
	}
};
