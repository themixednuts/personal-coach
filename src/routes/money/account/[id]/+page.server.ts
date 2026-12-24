import { error } from '@sveltejs/kit';
import { isoDay } from '#lib/dates.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { segment } from '#lib/server/effect/http.js';
import { budgetRead, budgetWrite } from '#lib/server/money/api.js';
import { Payees, ReconciliationPreview, Register } from '#lib/server/money/contracts.js';
import {
	failed,
	field,
	invalid,
	isDay,
	keyOf,
	positiveAmount,
	revisionOf,
	signedAmount,
	writeForm
} from '#lib/server/money/forms.js';
import { requestIds, withBudget } from '#lib/server/money/view.js';
import { toMilliunits } from '#lib/money.js';
import type { Actions, PageServerLoad } from './$types.js';

/**
 * One account's register (the v2 Transactions list), live from the budget: newest first with
 * the running balance, split lines and transfer peers, and the rows waiting for approval.
 * Every edit carries the full editable state and the row's own revision (ynab-rs rule).
 */
export const load: PageServerLoad = async (event) => {
	const { url, params, setHeaders } = event;
	setHeaders({ 'cache-control': 'private, no-store' });
	const page = Math.min(10_000, Math.max(1, Number(url.searchParams.get('page')) || 1));
	const search = (url.searchParams.get('q') ?? '').trim().slice(0, 100);
	const approval = url.searchParams.get('approval') === 'needs-approval' ? 'needs-approval' : 'all';
	const query = new URLSearchParams({ pageSize: '50', page: String(page), approval });
	if (search) query.set('search', search);
	const view = await runLoad(
		event,
		withBudget(() => ({
			register: budgetRead(`accounts/${segment(params.id)}/register?${query}`, Register),
			payees: budgetRead('payees', Payees)
		}))
	);
	if (view.refused?.httpStatus === 404) error(404, 'Account not found.');
	const account =
		view.data?.register.accounts.find((a) => a.id === view.data?.register.selectedAccountId) ??
		null;
	return {
		view,
		account,
		filters: { page, search, approval },
		txId: url.searchParams.get('tx'),
		today: isoDay(Date.now()),
		requestIds: requestIds('add', 'edit', 'approve', 'transfer', 'remove', 'reconcile', 'status')
	};
};

type Line = {
	categoryKind: 'category' | 'ready-to-assign';
	categoryId?: string;
	memo: string;
	amountMilliunits: number;
};

/** "category:<id>" or "rta" → the category fields. */
function target(value: string): Pick<Line, 'categoryKind' | 'categoryId'> | null {
	if (value === 'rta') return { categoryKind: 'ready-to-assign' };
	if (value.startsWith('category:') && value.length > 9)
		return { categoryKind: 'category', categoryId: value.slice(9) };
	return null;
}

/** The split rows (line0…line7): blank rows are skipped; each needs a category and an amount. */
function splitLines(data: FormData, sign: number): Line[] | string {
	const lines: Line[] = [];
	for (let i = 0; i < 8; i++) {
		const raw = field(data, `line${i}Amount`);
		const where = field(data, `line${i}Category`);
		if (!raw && !where) continue;
		const amount = toMilliunits(raw);
		const kind = target(where);
		if (amount === null || amount === 0) return `Split line ${i + 1}: enter an amount.`;
		if (!kind) return `Split line ${i + 1}: choose a category.`;
		const memo = field(data, `line${i}Memo`).slice(0, 500);
		lines.push({ ...kind, memo, amountMilliunits: sign * Math.abs(amount) });
	}
	if (lines.length < 2) return 'A split needs at least two lines.';
	return lines;
}

/** The editable state from the transaction form (add and edit share it). */
function transactionBody(data: FormData) {
	const amount = signedAmount(data, 'amount');
	const date = field(data, 'date');
	const payee = field(data, 'payee').slice(0, 100);
	const memo = field(data, 'memo').slice(0, 500);
	const cleared = field(data, 'cleared') === 'cleared' ? 'cleared' : 'uncleared';
	if (amount === null || amount === 0) return 'Enter an amount like 12.50.';
	if (!isDay(date)) return 'Choose a date.';
	if (!payee) return 'Enter a payee.';
	const base = { date, payee, memo, amountMilliunits: amount, clearedStatus: cleared };
	if (field(data, 'mode') === 'split') {
		const lines = splitLines(data, Math.sign(amount));
		if (typeof lines === 'string') return lines;
		const total = lines.reduce((sum, l) => sum + l.amountMilliunits, 0);
		if (total !== amount) return 'The split lines must add up to the amount.';
		return { ...base, categoryKind: 'split', splitLines: lines };
	}
	const where = target(field(data, 'category'));
	if (!where) return 'Choose a category.';
	return { ...base, ...where };
}

export const actions: Actions = {
	/** A new transaction (single category or split): no revision needed. */
	add: async (event) => {
		const data = await event.request.formData();
		const accountId = event.params.id;
		if (field(data, 'mode') === 'transfer') {
			const to = field(data, 'transferAccountId');
			const amount = positiveAmount(data, 'amount');
			const date = field(data, 'date');
			const memo = field(data, 'memo').slice(0, 500);
			if (!to || to === accountId) return invalid('add', 'Choose the other account.');
			if (!amount) return invalid('add', 'Enter an amount like 100.00.');
			if (!isDay(date)) return invalid('add', 'Choose a date.');
			const outflow = field(data, 'direction') !== 'inflow';
			return writeForm(
				event,
				'add',
				budgetWrite('POST', 'transfers', {
					requestId: keyOf(data),
					body: {
						fromAccountId: outflow ? accountId : to,
						toAccountId: outflow ? to : accountId,
						date,
						amountMilliunits: amount,
						...(memo ? { memo } : {})
					}
				}),
				{ data, done: 'Transfer added.', back: `/money/account/${segment(accountId)}` }
			);
		}
		const body = transactionBody(data);
		if (typeof body === 'string') return invalid('add', body);
		return writeForm(
			event,
			'add',
			budgetWrite('POST', 'transactions', { requestId: keyOf(data), body: { accountId, ...body } }),
			{ data, done: 'Transaction added.', back: `/money/account/${segment(accountId)}` }
		);
	},

	/** Saves a transaction's full editable state against its own revision. */
	edit: async (event) => {
		const data = await event.request.formData();
		const id = field(data, 'id');
		const form = `edit:${id}`;
		const body = transactionBody(data);
		if (!id) return invalid(form, 'Reload and try again.');
		if (typeof body === 'string') return invalid(form, body);
		return writeForm(
			event,
			form,
			budgetWrite('PATCH', `transactions/${segment(id)}`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body
			}),
			{ data, done: 'Transaction saved.', back: `/money/account/${segment(event.params.id)}` }
		);
	},

	/** Approves an imported transaction (keeps its flag). */
	approve: async (event) => {
		const data = await event.request.formData();
		const id = field(data, 'id');
		const flag = field(data, 'flag');
		return writeForm(
			event,
			`approve:${id}`,
			budgetWrite('PATCH', `transactions/${segment(id)}/review`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: { approved: true, flag: flag || null }
			}),
			{ data, done: 'Approved.', back: `/money/account/${segment(event.params.id)}` }
		);
	},

	/**
	 * A transfer's date, amount and memo (both legs), against the transfer's revision. ynab-rs
	 * replaces all of it, so both sides' cleared status goes back as it was.
	 */
	editTransfer: async (event) => {
		const data = await event.request.formData();
		const transferId = field(data, 'transferId');
		const form = `edit:${field(data, 'id')}`;
		const amount = positiveAmount(data, 'amount');
		const date = field(data, 'date');
		const memo = field(data, 'memo').slice(0, 500);
		if (!transferId) return invalid(form, 'Reload and try again.');
		if (!amount) return invalid(form, 'Enter an amount like 100.00.');
		if (!isDay(date)) return invalid(form, 'Choose a date.');
		const fromClearedStatus = field(data, 'fromCleared');
		const toClearedStatus = field(data, 'toCleared');
		if (![fromClearedStatus, toClearedStatus].every((s) => s === 'cleared' || s === 'uncleared'))
			return invalid(form, 'Reload and try again.');
		return writeForm(
			event,
			form,
			budgetWrite('PATCH', `transfers/${segment(transferId)}`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: { date, amountMilliunits: amount, memo, fromClearedStatus, toClearedStatus }
			}),
			{ data, done: 'Transfer saved.', back: `/money/account/${segment(event.params.id)}` }
		);
	},

	/** Removes both legs of a transfer. */
	removeTransfer: async (event) => {
		const data = await event.request.formData();
		const transferId = field(data, 'transferId');
		return writeForm(
			event,
			`edit:${field(data, 'id')}`,
			budgetWrite('DELETE', `transfers/${segment(transferId)}`, {
				requestId: keyOf(data),
				revision: revisionOf(data)
			}),
			{ data, done: 'Transfer removed.', back: `/money/account/${segment(event.params.id)}` }
		);
	},

	/** Closes the account, or opens it again. The budget refuses while it has money or a bank. */
	status: async (event) => {
		const data = await event.request.formData();
		const name = field(data, 'name');
		const status = field(data, 'status');
		if (!name || (status !== 'closed' && status !== 'active'))
			return invalid('status', 'Reload and try again.');
		return writeForm(
			event,
			'status',
			budgetWrite('PATCH', `accounts/${segment(event.params.id)}`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: { name, status, replacedByAccountId: null }
			}),
			{
				data,
				done: status === 'closed' ? 'Account closed.' : 'Account reopened.',
				back: '/money/accounts'
			}
		);
	},

	/** What reconciling would do at this statement balance; nothing changes. */
	reconcilePreview: async (event) => {
		const data = await event.request.formData();
		const balance = toMilliunits(field(data, 'statementBalance'));
		const asOf = field(data, 'asOfDate');
		if (balance === null) return invalid('reconcile', "Enter the statement's balance.");
		if (!isDay(asOf)) return invalid('reconcile', "Choose the statement's date.");
		const query = new URLSearchParams({
			asOfDate: asOf,
			statementBalanceMilliunits: String(balance)
		});
		const read = await runAction(
			event,
			budgetRead(
				`accounts/${segment(event.params.id)}/reconciliation/preview?${query}`,
				ReconciliationPreview,
				true
			),
			{ failure: (problem) => ({ form: 'reconcile', message: problem.message }) }
		);
		if (failed(read)) return read;
		if (read.kind !== 'live') return invalid('reconcile', read.message);
		return { form: 'reconcile', reconcile: read.data, statementBalance: balance };
	},

	/** Locks cleared transactions at the statement balance (with an adjustment if asked). */
	reconcile: async (event) => {
		const data = await event.request.formData();
		const balance = Number(field(data, 'statementBalanceMilliunits'));
		const asOf = field(data, 'asOfDate');
		if (!Number.isInteger(balance) || !isDay(asOf))
			return invalid('reconcile', 'Reload and try again.');
		return writeForm(
			event,
			'reconcile',
			budgetWrite('POST', `accounts/${segment(event.params.id)}/reconciliation`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: {
					asOfDate: asOf,
					statementBalanceMilliunits: balance,
					createAdjustment: field(data, 'createAdjustment') === 'on'
				}
			}),
			{ data, done: 'Reconciled.', back: `/money/account/${segment(event.params.id)}` }
		);
	}
};
