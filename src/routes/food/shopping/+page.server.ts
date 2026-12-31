import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { readDinners } from '#lib/server/dinners.js';
import { whenAvailable, type CoachError } from '#lib/server/effect/errors.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import type { CoachApi } from '#lib/server/effect/http.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { placeOf } from '#lib/server/kitchen-forms.js';
import { listPantry, pastItems, type PantryLocation } from '#lib/server/pantry.js';
import { readShopping, type ShoppingLine } from '#lib/server/shopping.js';
import type { Actions, PageServerLoad, RequestEvent } from './$types.js';

/** Where a food is kept that wasn't here before. */
const keptIn: Partial<Record<ShoppingLine['aisle'], PantryLocation>> = {
	produce: 'fridge',
	meat: 'fridge',
	dairy: 'fridge',
	frozen: 'freezer'
};
const goesTo = (line: ShoppingLine, last: PantryLocation | undefined) =>
	last ?? (line.reason === 'manual' ? null : (keptIn[line.aisle] ?? 'pantry'));

/**
 * The shopping list, by aisle. What a recipe needs, what ran out and what was in the kitchen before
 * goes there when it is ticked, where it was kept last; anything else ("Paper towels") is only
 * ticked.
 */
export const load: PageServerLoad = async (event) => {
	event.depends('coach:kitchen');
	const [lines, past, pantry, week] = await runLoad(
		event,
		Effect.all(
			[
				readShopping,
				whenAvailable(pastItems),
				whenAvailable(listPantry),
				whenAvailable(readDinners(null))
			],
			{ concurrency: 'unbounded' }
		)
	);
	const last = new Map(past?.map((item) => [item.foodKey, item.location]));
	/** One food's lines stand together, where its first one was added. */
	const first = (line: { foodKey: string }) => lines.findIndex((l) => l.foodKey === line.foodKey);
	return {
		requestId: crypto.randomUUID(),
		budgetLeftCents: week?.budgetLeftCents ?? null,
		lines: lines
			.toSorted((a, b) => first(a) - first(b))
			.map((line) => ({
				...line,
				goesTo: goesTo(line, last.get(line.foodKey)),
				isIn: pantry?.find((item) => item.id === line.itemId)?.location ?? null
			}))
	};
};

const act = (
	event: RequestEvent,
	program: Effect.Effect<{ message?: string }, CoachError, CoachApi>
) =>
	runAction(
		event,
		Effect.map(program, ({ message }) => ({ message: message ?? '' })),
		{
			redirectTo: () => '/food/shopping',
			failure: (problem) => ({
				message: problem.status < 500 ? problem.message : "Couldn't save. Try again."
			})
		}
	);
const context = { context: owner };
const idIn = async (event: RequestEvent) =>
	String((await event.request.formData()).get('id') ?? '');

export const actions: Actions = {
	add: async (event) => {
		const form = await event.request.formData();
		const name = String(form.get('name') ?? '').trim();
		if (!name) return fail(422, { message: 'Enter what to buy.' });
		return act(event, invokeAction('add_shopping_item', { name, ...requestIdOf(form) }, context));
	},

	tick: async (event) => {
		const form = await event.request.formData();
		const location = placeOf(form.get('location'));
		const input = { id: String(form.get('id') ?? ''), ticked: true };
		return act(
			event,
			invokeAction('tick_shopping_item', location ? { ...input, location } : input, context)
		);
	},

	untick: async (event) =>
		act(
			event,
			invokeAction('tick_shopping_item', { id: await idIn(event), ticked: false }, context)
		),

	/** Ticked without going anywhere, and now it does. */
	putAway: async (event) => {
		const form = await event.request.formData();
		const id = String(form.get('id') ?? '');
		const location = placeOf(form.get('location')) ?? 'pantry';
		return act(
			event,
			Effect.andThen(
				invokeAction('tick_shopping_item', { id, ticked: false }, context),
				invokeAction('tick_shopping_item', { id, ticked: true, location }, context)
			)
		);
	},

	remove: async (event) =>
		act(event, invokeAction('remove_shopping_item', { id: await idIn(event) }, context)),

	restore: async (event) =>
		act(event, invokeAction('restore_shopping_item', { id: await idIn(event) }, context))
};
