import { error, fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { isGone, sameFood } from '#lib/kitchen/shelf.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { changeItem, listRanOut, typedNumber, undoItemChange } from '#lib/server/kitchen-forms.js';
import { today } from '#lib/server/nutrition.js';
import { listEveryItem, pantryHistory, type PantryItem } from '#lib/server/pantry.js';
import { readShopping } from '#lib/server/shopping.js';
import type { Actions, PageServerLoad } from './$types.js';

/** One food: its batches, and everything that happened to them. */
export const load: PageServerLoad = async (event) => {
	event.depends('coach:kitchen');
	const { id } = event.params;
	const [every, shopping] = await runLoad(
		event,
		Effect.all([listEveryItem, whenAvailable(readShopping)], { concurrency: 'unbounded' })
	);
	const item = every.find((other) => other.id === id);
	if (!item) error(404, "That isn't in your kitchen.");
	const batches = sameFood(every, item).filter(
		(other) => other.id === id || (!isGone(other) && other.deletedAt === null)
	);
	const history = await runLoad(
		event,
		Effect.forEach(
			batches,
			(batch) =>
				Effect.map(pantryHistory(batch.id), (lines) =>
					lines.map((line) => ({ ...line, itemId: batch.id }))
				),
			{ concurrency: 6 }
		)
	);
	return {
		today: today(),
		requestId: crypto.randomUUID(),
		item,
		batches,
		history: history.flat().sort((a, b) => b.seq - a.seq),
		listed: shopping?.some((l) => l.tickedAt === null && l.foodKey === item.foodKey) ?? false
	};
};

export const actions: Actions = {
	change: changeItem,
	undo: undoItemChange,
	ranOut: listRanOut,

	/** The price paid for an item added without one (only real prices; it prices recipes). */
	price: async (event) => {
		const form = await event.request.formData();
		const id = String(form.get('id') ?? '');
		const dollars = typedNumber(String(form.get('price') ?? '').trim());
		const cents = Math.round((dollars ?? 0) * 100);
		if (!(cents >= 1 && cents <= 10_000_000))
			return fail(422, { message: 'Enter the price paid, like 1.29.' });
		return runAction(
			event,
			Effect.map(
				invokeAction('set_pantry_price', { id, cents, ...requestIdOf(form) }, { context: owner }),
				(result) => ({ message: result.message ?? '' })
			),
			{
				redirectTo: () => `/food/pantry/${encodeURIComponent(id)}`,
				failure: (problem) => ({
					message:
						problem.status === 409
							? 'This item already has a price.'
							: problem.status < 500
								? problem.message
								: "Couldn't save the price. Try again."
				})
			}
		);
	},

	/** Eats servings of leftovers: out of the kitchen, and in the diary when its nutrition is known. */
	eat: async (event) => {
		const form = await event.request.formData();
		const servings = typedNumber(String(form.get('servings') ?? '').trim());
		if (!servings) return fail(422, { message: 'Enter how many servings you ate, like 1.' });
		return runAction(
			event,
			Effect.map(
				invokeAction(
					'eat_leftovers',
					{ id: String(form.get('id') ?? ''), servings, day: today(), ...requestIdOf(form) },
					{ context: owner }
				),
				(result) => ({ item: result.item as PantryItem, message: result.message ?? '' })
			),
			{
				redirectTo: ({ item }) => `/food/pantry/${encodeURIComponent(item.id)}`,
				failure: (problem) => ({
					message: problem.status < 500 ? problem.message : "Couldn't save. Try again."
				})
			}
		);
	}
};
