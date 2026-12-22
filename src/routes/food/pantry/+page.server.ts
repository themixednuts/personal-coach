import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { today } from '#lib/server/nutrition.js';
import {
	listPantry,
	pantryLocations,
	type PantryItem,
	type PantryLocation
} from '#lib/server/pantry.js';
import { readStaples, saveStaples } from '#lib/server/preferences.js';
import type { Actions, PageServerLoad } from './$types.js';

/** Food · Pantry: what is on hand, the staples left out of suggestions, and adding items. */
export const load: PageServerLoad = async (event) => {
	const { url, depends } = event;
	depends('coach:kitchen');
	// Each part has its own "unavailable" state; a contract mismatch fails the page.
	const [pantry, staples] = await runLoad(
		event,
		Effect.all([whenAvailable(listPantry), whenAvailable(readStaples)], {
			concurrency: 'unbounded'
		})
	);
	return {
		today: today(),
		requestId: crypto.randomUUID(),
		// Without JavaScript the search box filters on the server and a tile opens `?item=`.
		q: (url.searchParams.get('q') ?? '').trim().slice(0, 80),
		item: url.searchParams.get('item'),
		pantry,
		staples
	};
};

/** Enhanced submits get data back (for Undo); plain form posts get a fresh page (PRG). */
const pantryPage = '/food/pantry';
const location = (value: FormDataEntryValue | null): PantryLocation =>
	pantryLocations.includes(value as PantryLocation) ? (value as PantryLocation) : 'pantry';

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

	addItem: async (event) => {
		const form = await event.request.formData();
		const name = String(form.get('name') ?? '').trim();
		const barcode = String(form.get('barcode') ?? '').replace(/\s+/g, '');
		const unit = String(form.get('unit') ?? '').trim();
		const quantity = Number(form.get('quantity'));
		const expiresOn = String(form.get('expiresOn') ?? '');
		// Optional price paid, in dollars; blank means unknown (never zero).
		const priceText = String(form.get('price') ?? '').trim();
		const priceCents = priceText ? Math.round(Number(priceText.replace(',', '.')) * 100) : null;
		const draft = {
			name,
			barcode,
			unit,
			quantity: String(form.get('quantity') ?? ''),
			expiresOn,
			price: priceText,
			location: location(form.get('location'))
		};
		if (!name && !barcode)
			return fail(422, { add: { ...draft, message: 'Name the item or scan its barcode.' } });
		if (!(quantity > 0))
			return fail(422, { add: { ...draft, message: 'Enter how many you have.' } });
		if (priceCents !== null && !(priceCents >= 1 && priceCents <= 10_000_000))
			return fail(422, {
				add: { ...draft, message: 'Enter the price paid, like 3.49, or leave it blank.' }
			});
		const program = Effect.map(
			invokeAction(
				'add_pantry_item',
				{
					location: draft.location,
					...(barcode ? { barcode } : {}),
					...(name ? { name } : {}),
					quantity,
					...(unit ? { unit } : {}),
					...(/^\d{4}-\d{2}-\d{2}$/.test(expiresOn) ? { expiresOn } : {}),
					...(priceCents !== null ? { price: { cents: priceCents } } : {}),
					...requestIdOf(form)
				},
				{ context: owner }
			),
			(result) => ({ added: result.item as PantryItem })
		);
		return runAction(event, program, {
			redirectTo: () => pantryPage,
			failure: (problem) => ({
				add: {
					...draft,
					message: problem.status === 422 ? problem.message : "Couldn't add the item. Try again."
				}
			})
		});
	},

	/** The price paid for an item added without one (only real prices; it prices recipes). */
	price: async (event) => {
		const form = await event.request.formData();
		const id = String(form.get('id') ?? '');
		const cents = Math.round(Number(String(form.get('price') ?? '').replace(',', '.')) * 100);
		if (!(cents >= 1 && cents <= 10_000_000))
			return fail(422, { price: { message: 'Enter the price paid, like 1.29.' } });
		return runAction(
			event,
			Effect.as(
				invokeAction('set_pantry_price', { id, cents, ...requestIdOf(form) }, { context: owner }),
				{
					priced: id
				}
			),
			{
				redirectTo: () => `/food/pantry?item=${encodeURIComponent(id)}#pantry-item`,
				failure: (problem) => ({
					price: {
						message:
							problem.status === 409
								? 'This item already has a price.'
								: problem.status === 422
									? problem.message
									: "Couldn't save the price. Try again."
					}
				})
			}
		);
	},

	/** Steps a count up or down. Stepping below one removes the item (undoable). */
	step: async (event) => {
		const form = await event.request.formData();
		const id = String(form.get('id') ?? '');
		const next = Number(form.get('quantity'));
		if (!Number.isFinite(next)) return fail(422, { message: 'Check the amount.' });
		// Below one is "used up": the action removes it (undoable).
		const program = invokeAction(
			'set_pantry_quantity',
			{
				id,
				version: Number(form.get('version')) || 0,
				quantity: Math.max(0, next),
				...requestIdOf(form)
			},
			{ context: owner }
		);
		return runAction(event, Effect.as(program, { removed: next <= 0 }), {
			redirectTo: () =>
				next <= 0 ? pantryPage : `${pantryPage}?item=${encodeURIComponent(id)}#pantry-item`,
			failure: (problem) => ({
				message:
					problem.status === 409
						? 'That item changed. Showing the latest.'
						: "Couldn't update the item."
			})
		});
	},

	remove: async (event) => {
		const id = String((await event.request.formData()).get('id') ?? '');
		return runAction(
			event,
			Effect.as(invokeAction('remove_pantry_item', { id }, { context: owner }), { removed: true }),
			{
				redirectTo: () => pantryPage,
				failure: () => ({ message: "Couldn't remove the item." })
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
				redirectTo: () => pantryPage,
				failure: () => ({ message: "Couldn't restore the item." })
			}
		);
	}
};
