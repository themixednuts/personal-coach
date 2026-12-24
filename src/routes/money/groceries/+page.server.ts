import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { moneyStatus, readGroceries, skipGrocery } from '#lib/server/money/api.js';
import { failed, field } from '#lib/server/money/forms.js';
import { gateOf, summaryOf } from '#lib/server/money/view.js';
import { boughtItems } from '#lib/server/pantry.js';
import type { Actions, PageServerLoad } from './$types.js';

/**
 * Log grocery prices: outflows in the owner's grocery categories over the last 180 days that
 * aren't itemised or skipped yet, newest first. Each opens to add what was bought, with package
 * sizes; prices then feed recipe costs. Nothing is guessed.
 */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	const [status, groceries, bought] = await runLoad(
		event,
		Effect.all([moneyStatus(), readGroceries, whenAvailable(boughtItems)], { concurrency: 3 })
	);
	return { summary: summaryOf(status), gate: gateOf(status), groceries, bought };
};

export const actions: Actions = {
	/** Skips a transaction (it leaves the list); `undo` brings it back. */
	skip: async (event) => {
		const form = await event.request.formData();
		const id = field(form, 'transactionId');
		const undo = field(form, 'undo') === '1';
		const result = await runAction(event, skipGrocery(id, !undo), {
			failure: (problem) => ({ form: `item:${id}`, message: problem.message })
		});
		if (failed(result)) return result;
		if (result)
			return fail(result.kind === 'refused' ? result.httpStatus : 409, {
				form: `item:${id}`,
				message: result.message
			});
		return { form: `item:${id}`, ok: true as const, id, undone: undo };
	}
};
