import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { budgetRead, moneyStatus, readOutbox, syncOutbox } from '#lib/server/money/api.js';
import { Accounts, MonthPlan } from '#lib/server/money/contracts.js';
import { failed, field } from '#lib/server/money/forms.js';
import { gateOf, summaryOf } from '#lib/server/money/view.js';
import type { Actions, PageServerLoad } from './$types.js';

/**
 * Money › Waiting to sync: everything kept here and not (yet) in the budget, oldest first.
 * - Cash entries need the owner's account, payee and category before they're sent;
 * - waiting changes replay in order on their own (every 30 s, on reconnect, or Retry);
 * - refused replays sit on the review list with ynab-rs's reason until discarded.
 * It works without a connection: the list is coach-server's own.
 */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	const [status, outbox] = await runLoad(
		event,
		Effect.all([moneyStatus(), readOutbox(true)], { concurrency: 2 })
	);
	const connected = status.status === 'connected';
	const needsDetails = outbox.items.some((i) => i.state === 'needsDetails' && !i.discardedAt);
	// Pickers for completing cash entries, only when they can be sent.
	const [accounts, plan] =
		connected && needsDetails
			? await runLoad(
					event,
					Effect.all([budgetRead('accounts', Accounts), budgetRead('months/current', MonthPlan)], {
						concurrency: 2
					})
				)
			: [null, null];
	return {
		summary: summaryOf(status),
		gate: gateOf(status),
		outbox,
		accounts:
			accounts?.kind === 'live'
				? accounts.data.accounts
						.filter((a) => a.status !== 'closed')
						.map((a) => ({ id: a.id, name: a.name }))
				: null,
		groups:
			plan?.kind === 'live'
				? plan.data.groups
						.filter((g) => !g.hidden)
						.map((g) => ({
							name: g.name,
							categories: g.categories
								.filter((c) => !c.hidden)
								.map((c) => ({ id: c.id, name: c.name }))
						}))
						.filter((g) => g.categories.length)
				: null,
		requestIds: Object.fromEntries(outbox.items.map((i) => [i.id, crypto.randomUUID()])) as Record<
			string,
			string
		>
	};
};

const back = '/money/sync';

const change = (name: 'discard_money_change' | 'restore_money_change') =>
	(async (event) => {
		const form = await event.request.formData();
		const id = field(form, 'id');
		return runAction(
			event,
			Effect.map(invokeAction(name, { id }, { context: owner }), (r) => ({
				form: `item:${id}`,
				ok: true as const,
				message: String(r.message ?? 'Done.')
			})),
			{
				redirectTo: () => back,
				failure: (problem) => ({ form: `item:${id}`, message: problem.message })
			}
		);
	}) satisfies Actions[string];

export const actions: Actions = {
	discard: change('discard_money_change'),
	restore: change('restore_money_change'),

	/** Gives a cash entry its account, payee and category, and sends it (or keeps it waiting). */
	complete: async (event) => {
		const form = await event.request.formData();
		const id = field(form, 'id');
		const where = field(form, 'category');
		const name = `item:${id}`;
		const accountId = field(form, 'accountId');
		const payee = field(form, 'payee').slice(0, 120);
		if (!accountId) return fail(422, { form: name, message: 'Choose an account.' });
		if (!payee) return fail(422, { form: name, message: 'Enter a payee.' });
		if (where !== 'rta' && !where.startsWith('category:'))
			return fail(422, { form: name, message: 'Choose a category, or Ready to assign.' });
		const input = {
			id,
			accountId,
			payee,
			categoryKind: where === 'rta' ? ('ready-to-assign' as const) : ('category' as const),
			...(where === 'rta' ? {} : { categoryId: where.slice(9) }),
			...requestIdOf(form)
		};
		return runAction(
			event,
			Effect.map(invokeAction('complete_cash_entry', input, { context: owner }), (r) => ({
				form: name,
				ok: true as const,
				message: String(r.message ?? 'Sent.')
			})),
			{ redirectTo: () => back, failure: (problem) => ({ form: name, message: problem.message }) }
		);
	},

	/** Retry now: replays waiting changes in order. */
	retry: async (event) => {
		const result = await runAction(event, syncOutbox, {
			failure: (problem) => ({ form: 'retry', message: problem.message })
		});
		if (failed(result)) return result;
		const left = result.counts.waiting;
		return {
			form: 'retry',
			ok: true as const,
			message: left ? `${left} still waiting to sync.` : 'Everything waiting has been sent.'
		};
	}
};
