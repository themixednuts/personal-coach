import { Effect, Schema } from 'effect';
import { plusDays } from '#lib/dates.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { segment } from '#lib/server/effect/http.js';
import { askOf, bankDay } from '#lib/money/bank.js';
import { budgetRead, budgetWrite } from '#lib/server/money/api.js';
import {
	Accounts,
	BankFeeds,
	BankItems,
	Transactions,
	type BankItem
} from '#lib/server/money/contracts.js';
import { field, invalid, keyOf, revisionOf, writeForm } from '#lib/server/money/forms.js';
import { requestIds, withBudget } from '#lib/server/money/view.js';
import type { Actions, PageServerLoad } from './$types.js';

/** The list says which entry an item is matched with, not what is in it: looked up around its day. */
const entryOf = (item: BankItem, timeZone: string) => {
	const day = bankDay(item.postedAtMillis, timeZone);
	const query = new URLSearchParams({
		accountId: item.budgetAccountId,
		fromDate: plusDays(day, -45),
		throughDate: plusDays(day, 45),
		pageSize: '100'
	});
	return budgetRead(`transactions?${query}`, Transactions).pipe(
		Effect.map((read) =>
			read.kind === 'live'
				? (read.data.transactions.find((t) => t.id === item.transactionId) ?? null)
				: null
		),
		// The question can be asked without it.
		Effect.orElseSucceed(() => null)
	);
};

/**
 * Money › Bank: each bank feed's health and the imported items waiting for review, with the
 * budget's own match candidates. Adding, relinking or removing a bank happens only in the
 * budget (`manageUrl`).
 */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	const attention = event.url.searchParams.get('show') === 'all' ? 'all' : 'review';
	const { view, entries } = await runLoad(
		event,
		Effect.gen(function* () {
			const view = yield* withBudget(() => ({
				items: budgetRead(`bank-items?attention=${attention}`, BankItems),
				feeds: budgetRead('bank-feeds', BankFeeds),
				accounts: budgetRead('accounts', Accounts)
			}));
			const asking = (view.data?.items.items ?? []).filter((item) =>
				['changed', 'gone'].includes(askOf(item))
			);
			const found = yield* Effect.forEach(
				asking,
				(item) =>
					Effect.map(
						entryOf(item, view.summary.timeZone),
						(entry) => [item.itemId, entry] as const
					),
				{ concurrency: 4 }
			);
			return { view, entries: Object.fromEntries(found) };
		})
	);
	return { view, entries, attention, requestIds: requestIds('item') };
};

/** An answer about one item, checked against the budget the owner saw. */
const answer = (action: 'add' | 'leave-out' | 'unmatch', done: string) =>
	(async (event) => {
		const data = await event.request.formData();
		const itemId = field(data, 'itemId');
		if (!itemId) return invalid('item:', 'Reload and try again.');
		return writeForm(
			event,
			`item:${itemId}`,
			budgetWrite('POST', `bank-items/${segment(itemId)}/${action}`, {
				requestId: keyOf(data),
				revision: revisionOf(data)
			}),
			{ data, done, back: '/money/bank' }
		);
	}) satisfies Actions[string];

/** The entry as the page showed it: ynab-rs replaces all of what can be edited. */
const EntryState = Schema.fromJsonString(
	Schema.Struct({
		date: Schema.String,
		payee: Schema.String,
		memo: Schema.String,
		categoryKind: Schema.String,
		categoryId: Schema.NullOr(Schema.String),
		clearedStatus: Schema.String
	})
);

export const actions: Actions = {
	/** Says that an item is an entry the budget has: one of its candidates, or the one it's with. */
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
			{ data, done: field(data, 'done') || 'Matched.', back: '/money/bank' }
		);
	},

	/**
	 * Gives the matched entry the bank's amount, and then keeps it. These are two changes to the
	 * budget. The second is made for exactly the revision the first one committed, so if anything
	 * else came between them it is refused, and the item asks again.
	 */
	useAmount: async (event) => {
		const data = await event.request.formData();
		const itemId = field(data, 'itemId');
		const transactionId = field(data, 'transactionId');
		const form = `item:${itemId}`;
		const amount = Number(field(data, 'amountMilliunits'));
		const entry = Schema.decodeUnknownOption(EntryState)(field(data, 'entry'));
		if (!itemId || !transactionId || !Number.isInteger(amount) || !amount || entry._tag === 'None')
			return invalid(form, 'Reload and try again.');
		const requestId = keyOf(data);
		const corrected = budgetWrite('PATCH', `transactions/${segment(transactionId)}`, {
			requestId,
			revision: revisionOf(data, 'entryRevision'),
			body: { ...entry.value, amountMilliunits: amount }
		});
		const both = Effect.flatMap(corrected, (result) =>
			result.kind === 'applied' && result.change?.budgetRevision
				? budgetWrite('POST', `bank-items/${segment(itemId)}/match`, {
						requestId: `${requestId}-keep`,
						revision: result.change.budgetRevision,
						body: { transactionId }
					})
				: Effect.succeed(result)
		);
		return writeForm(event, form, both, {
			data,
			done: 'Your entry has the bank’s amount now.',
			back: '/money/bank'
		});
	},

	add: answer('add', 'Added. Give it a category in its account.'),
	leaveOut: answer('leave-out', 'Left out of your budget.'),
	/** Undoes a match; a settled item comes back for review. */
	unmatch: answer('unmatch', 'Unmatched.')
};
