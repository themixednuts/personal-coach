import { fail, redirect } from '@sveltejs/kit';
import { Effect } from 'effect';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { failed as isActionFailure } from '#lib/server/money/forms.js';
import { budgetRead, disconnect, moneyStatus, updateConnection } from '#lib/server/money/api.js';
import { MonthPlan } from '#lib/server/money/contracts.js';
import type { Actions, PageServerLoad } from './$types.js';

/**
 * Settings › Budget: the connection to ynab-rs through coach-server. coach-server holds the
 * tokens; this page only starts the sign-in (the browser follows the authorize redirect),
 * chooses the budget and the grocery categories, and disconnects.
 */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	const refresh = event.url.searchParams.has('refresh');
	const status = await runLoad(event, moneyStatus(refresh));
	// Grocery categories come from the live plan; only when connected.
	const plan =
		status.status === 'connected'
			? await runLoad(event, budgetRead('months/current', MonthPlan))
			: null;
	const categories =
		plan?.kind === 'live'
			? plan.data.groups
					.filter((g) => !g.hidden)
					.map((g) => ({
						group: g.name,
						categories: g.categories
							.filter((c) => !c.hidden && c.kind === 'spending')
							.map((c) => ({ id: c.id, name: c.name }))
					}))
					.filter((g) => g.categories.length)
			: null;
	return {
		status,
		categories,
		connected: event.url.searchParams.get('connected') === '1',
		// A refused sign-in start, in the server's words (from ./connect).
		connectError: event.url.searchParams.get('connectError')?.slice(0, 300) ?? null
	};
};

const text = (form: FormData, key: string) => String(form.get(key) ?? '').trim();

export const actions: Actions = {
	/** Chooses the budget (one ynab-rs lists now). */
	choose: async (event) => {
		const form = await event.request.formData();
		const budgetId = text(form, 'budgetId');
		if (!budgetId) return fail(422, { form: 'choose', message: 'Choose a budget.' });
		return saveConnection(event, 'choose', { budgetId }, 'Budget chosen.');
	},

	/** Grocery categories: up to 20, for "Log grocery prices" and Today's grocery block. */
	groceries: async (event) => {
		const form = await event.request.formData();
		const ids = [...new Set(form.getAll('categoryId').map(String).filter(Boolean))];
		if (ids.length > 20)
			return fail(422, { form: 'groceries', message: 'Choose up to 20 categories.' });
		return saveConnection(
			event,
			'groceries',
			{ groceryCategoryIds: ids },
			'Grocery categories saved.'
		);
	},

	/** Forgets the tokens here. Waiting changes stay and sync after reconnecting. */
	disconnect: async (event) => {
		const done = await runAction(
			event,
			Effect.as(disconnect, { form: 'disconnect', ok: true as const }),
			{
				failure: (problem) => ({ form: 'disconnect', message: problem.message })
			}
		);
		if (isActionFailure(done)) return done;
		redirect(303, '/more/budget');
	}
};

async function saveConnection(
	event: Parameters<Actions[string]>[0],
	form: string,
	input: { budgetId?: string; groceryCategoryIds?: string[] },
	message: string
) {
	const saved = await runAction(event, updateConnection(input), {
		failure: (problem) => ({ form, message: problem.message })
	});
	if (isActionFailure(saved)) return saved;
	if (saved.kind === 'refused') return fail(409, { form, message: saved.message });
	if (!event.request.headers.has('x-sveltekit-action')) redirect(303, '/more/budget');
	return { form, ok: true as const, message };
}
