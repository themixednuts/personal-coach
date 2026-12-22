import { error, fail, redirect } from '@sveltejs/kit';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import {
	logGroceryPrices,
	readGroceries,
	skipGrocery,
	type PriceLine
} from '#lib/server/money/api.js';
import { failed, failureOf, field, isDay } from '#lib/server/money/forms.js';
import { toMilliunits } from '#lib/money.js';
import type { Actions, PageServerLoad } from './$types.js';

const ROWS = 8;

/** One grocery transaction: what was bought, each with its price and package size. */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	const groceries = await runLoad(event, readGroceries);
	if (groceries.kind !== 'live') redirect(303, '/money/groceries');
	const item = groceries.data.items.find((i) => i.transactionId === event.params.transactionId);
	if (!item) error(404, 'That transaction is itemised, skipped, or not a grocery transaction.');
	return { item, rows: ROWS, requestId: crypto.randomUUID() };
};

const enhanced = (request: Request) => request.headers.has('x-sveltekit-action');

export const actions: Actions = {
	save: async (event) => {
		const form = await event.request.formData();
		const date = field(form, 'date');
		const requestId = field(form, 'requestId');
		const lines: PriceLine[] = [];
		const drafts: { name: string; price: string; amount: string; unit: string }[] = [];
		for (let i = 0; i < ROWS; i++) {
			const draft = {
				name: field(form, `name${i}`).slice(0, 80),
				price: field(form, `price${i}`),
				amount: field(form, `amount${i}`),
				unit: field(form, `unit${i}`).slice(0, 20)
			};
			drafts.push(draft);
			if (!draft.name && !draft.price && !draft.amount && !draft.unit) continue;
			const milli = toMilliunits(draft.price);
			const amount = Number(draft.amount);
			if (!draft.name) return fail(422, { drafts, message: `Line ${i + 1}: what was it?` });
			if (milli === null || milli <= 0)
				return fail(422, { drafts, message: `${draft.name}: enter the price paid, like 3.49.` });
			if (!Number.isFinite(amount) || amount <= 0)
				return fail(422, { drafts, message: `${draft.name}: enter the package size, like 500.` });
			if (!draft.unit)
				return fail(422, { drafts, message: `${draft.name}: enter the unit, like g, ml or each.` });
			lines.push({ name: draft.name, cents: Math.round(milli / 10), amount, unit: draft.unit });
		}
		if (!lines.length) return fail(422, { drafts, message: 'Add at least one item.' });
		if (!isDay(date) || !/^[\x21-\x7e]{8,60}$/.test(requestId))
			return fail(422, { drafts, message: 'Reload and try again.' });
		const saved = await runAction(
			event,
			logGroceryPrices(event.params.transactionId, { requestId, date, items: lines }),
			{
				failure: (problem) => ({ drafts, message: failureOf('save', form, problem).message })
			}
		);
		if (failed(saved)) return saved;
		if (saved.kind !== 'saved')
			return fail('httpStatus' in saved ? saved.httpStatus : 409, {
				drafts,
				message: saved.message
			});
		if (!enhanced(event.request)) redirect(303, '/money/groceries');
		return { ok: true as const, count: saved.priceIds.length };
	},

	skip: async (event) => {
		const result = await runAction(event, skipGrocery(event.params.transactionId, true), {
			failure: (problem) => ({ message: problem.message })
		});
		if (failed(result)) return result;
		if (result) return fail(409, { message: result.message });
		redirect(303, '/money/groceries');
	}
};
