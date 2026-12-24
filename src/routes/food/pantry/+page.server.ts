import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import {
	changeItem,
	listRanOut,
	placeOf,
	typedNumber,
	undoItemChange
} from '#lib/server/kitchen-forms.js';
import { today } from '#lib/server/nutrition.js';
import { boughtItems, listPantry, pastItems, type PantryItem } from '#lib/server/pantry.js';
import { readStaples, saveStaples } from '#lib/server/preferences.js';
import { suggest } from '#lib/server/recipes.js';
import { readShopping } from '#lib/server/shopping.js';
import { foods, soonest } from '#lib/kitchen/shelf.js';
import type { Actions, PageServerLoad } from './$types.js';

/** Food · Pantry: what is on hand, the staples left out of suggestions, and adding items. */
export const load: PageServerLoad = async (event) => {
	const { url, depends } = event;
	depends('coach:kitchen');
	// Each part has its own "unavailable" state; a contract mismatch fails the page.
	const [[pantry, dishes], staples, shopping, past, bought] = await runLoad(
		event,
		Effect.all(
			[
				Effect.gen(function* () {
					const pantry = yield* whenAvailable(listPantry);
					return [pantry, yield* useUp(pantry ?? [])] as const;
				}),
				whenAvailable(readStaples),
				whenAvailable(readShopping),
				whenAvailable(pastItems),
				whenAvailable(boughtItems)
			],
			{ concurrency: 'unbounded' }
		)
	);
	return {
		today: today(),
		requestId: crypto.randomUUID(),
		// Without JavaScript the search box filters on the server and a tile opens `?item=`.
		q: (url.searchParams.get('q') ?? '').trim().slice(0, 80),
		item: url.searchParams.get('item'),
		/** A long shelf shown whole. */
		all: url.searchParams.get('all'),
		/** What a plain post just added. */
		added: (url.searchParams.get('added') ?? '').split(',').filter(Boolean),
		pantry,
		dishes,
		staples,
		toBuy: shopping?.filter((line) => line.tickedAt === null) ?? null,
		past,
		bought
	};
};

/** Dishes that need what should be used soon, the ones that use most of it first. */
function useUp(pantry: readonly PantryItem[]) {
	const uses = foods(pantry)
		.filter((food) => soonest(food.batches, today())?.soon)
		.flatMap(({ batches: [first] }) => (first.cookId || !first.foodKey ? [] : [first.foodKey]))
		.slice(0, 20);
	return uses.length
		? Effect.map(
				whenAvailable(suggest({ meal: 'any', uses, limit: 3 })),
				(page) =>
					page?.items.map(({ id, name, uses, breakdown }) => ({
						id,
						name,
						uses,
						have: breakdown.haveCount,
						need: breakdown.needCount
					})) ?? []
			)
		: Effect.succeed([]);
}

/** Enhanced submits get data back (for Undo); plain form posts get a fresh page (PRG). */
const pantryPage = '/food/pantry';
export const actions: Actions = {
	/** Adds (`add`) or removes (`remove`) one pantry staple, against the version shown. */
	staples: async (event) => {
		const { request } = event;
		const form = await request.formData();
		const version = Number(form.get('version'));
		const add = String(form.get('add') ?? '')
			.trim()
			.replace(/\s+/g, ' ')
			.slice(0, 40);
		const remove = String(form.get('remove') ?? '');
		if (!remove && !add) return fail(422, { staples: { message: 'Type a staple first.' } });
		const program = Effect.gen(function* () {
			const current = yield* readStaples;
			const known = (name: string) =>
				current.pantryStaples.some((s) => s.toLowerCase() === name.toLowerCase());
			// Adding a staple that's already there changes nothing.
			if (!remove && known(add)) return { stapleList: current.pantryStaples };
			const next = remove
				? current.pantryStaples.filter((s) => s !== remove)
				: [...current.pantryStaples, add];
			yield* saveStaples(next, Number.isFinite(version) ? version : current.version);
			return { stapleList: next };
		});
		return runAction(event, program, {
			redirectTo: () => `${pantryPage}#staples`,
			failure: (problem) => ({
				staples: {
					message:
						problem.status === 409
							? 'Staples changed elsewhere. Showing the latest.'
							: problem.status === 422
								? problem.message
								: "Couldn't save staples. Try again."
				}
			})
		});
	},

	/** Several at once, as typed; with a barcode, one product. */
	add: async (event) => {
		const form = await event.request.formData();
		const lines = String(form.get('lines') ?? '')
			.split(/\r?\n/)
			.map((line) => line.trim().slice(0, 160))
			.filter(Boolean);
		const place = placeOf(form.get('location'));
		const draft = { lines: lines.join('\n'), location: place ?? null };
		if (!lines.length) return fail(422, { add: draft, message: 'Enter what you have.' });
		if (lines.length > 50) return fail(422, { add: draft, message: 'Add up to 50 at a time.' });
		const program = Effect.map(
			invokeAction(
				'add_pantry_lines',
				{ lines, ...(place ? { location: place } : {}), ...requestIdOf(form) },
				{ context: owner }
			),
			(result) => ({ added: result.items as PantryItem[] })
		);
		return runAction(event, program, {
			redirectTo: ({ added }) => addedPage(added),
			failure: (problem) => ({
				add: draft,
				message: problem.status < 500 ? problem.message : "Couldn't add them. Try again."
			})
		});
	},

	/** One item with what is known of it: a scan, one added before, one from Money, or by hand. */
	addItem: async (event) => {
		const form = await event.request.formData();
		const text = (name: string) => String(form.get(name) ?? '').trim();
		const draft = {
			name: text('name'),
			barcode: text('barcode').replace(/\s+/g, ''),
			unit: text('unit'),
			quantity: text('quantity'),
			expiresOn: text('expiresOn'),
			price: text('price'),
			location: placeOf(form.get('location')) ?? null
		};
		const refuse = (message: string) => fail(422, { item: draft, message });
		if (!draft.name && !draft.barcode) return refuse('Name the item or scan its barcode.');
		if (draft.barcode && !/^\d{6,14}$/.test(draft.barcode))
			return refuse('A barcode has 6 to 14 digits.');
		const quantity = typedNumber(draft.quantity);
		if (quantity === undefined || quantity === 0)
			return refuse('Enter how much you have, or leave it blank.');
		// Blank means unknown, never zero.
		const price = typedNumber(draft.price);
		const cents = price ? Math.round(price * 100) : null;
		if (
			price === undefined ||
			price === 0 ||
			(cents !== null && !(cents >= 1 && cents <= 10_000_000))
		)
			return refuse('Enter the price paid, like 3.49, or leave it blank.');
		const program = Effect.map(
			invokeAction(
				'add_pantry_item',
				{
					...(draft.location ? { location: draft.location } : {}),
					...(draft.barcode ? { barcode: draft.barcode } : {}),
					...(draft.name ? { name: draft.name } : {}),
					...(quantity !== null ? { quantity } : {}),
					...(draft.unit ? { unit: draft.unit } : {}),
					...(/^\d{4}-\d{2}-\d{2}$/.test(draft.expiresOn) ? { expiresOn: draft.expiresOn } : {}),
					...(cents !== null ? { price: { cents } } : {}),
					...requestIdOf(form)
				},
				{ context: owner }
			),
			(result) => ({ added: [result.item as PantryItem] })
		);
		return runAction(event, program, {
			redirectTo: ({ added }) => addedPage(added),
			failure: (problem) => ({
				item: draft,
				message: problem.status < 500 ? problem.message : "Couldn't add the item. Try again."
			})
		});
	},

	/** Added by mistake. */
	remove: async (event) => {
		const id = String((await event.request.formData()).get('id') ?? '');
		return runAction(
			event,
			Effect.as(invokeAction('remove_pantry_item', { id }, { context: owner }), { removed: id }),
			{
				redirectTo: () => pantryPage,
				failure: () => ({ message: "Couldn't remove the item. Try again." })
			}
		);
	},

	restore: async (event) => {
		const id = String((await event.request.formData()).get('id') ?? '');
		return runAction(
			event,
			Effect.as(invokeAction('restore_pantry_item', { id }, { context: owner }), {
				restored: true
			}),
			{
				redirectTo: () => `${pantryPage}/${encodeURIComponent(id)}`,
				failure: () => ({ message: "Couldn't restore the item. Try again." })
			}
		);
	},

	change: changeItem,
	undo: undoItemChange,
	ranOut: listRanOut
};

/** Without JavaScript, the sheet again, with what was added. */
const addedPage = (added: readonly PantryItem[]) =>
	`${pantryPage}?added=${added.map((item) => item.id).join(',')}#add-item`;
