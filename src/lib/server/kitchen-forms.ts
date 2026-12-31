import { fail, type RequestEvent } from '@sveltejs/kit';
import { Effect, Schema } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { CoachValidationError } from './effect/errors.js';
import { requestIdOf, textField } from './effect/form.js';
import { runAction, type ActionProblem } from './effect/sveltekit.js';
import { today } from './nutrition.js';
import { pantryLocations, type PantryItem, type PantryLocation } from './pantry.js';

/**
 * The form actions every kitchen screen has for a batch: `change` does what its `do` button
 * says, `undo` takes one line of the ledger back. Plain posts end on the food's own page, whose
 * history has Undo on each line.
 */

const itemPage = (id: string) => `/food/pantry/${encodeURIComponent(id)}`;

export const placeOf = (value: FormDataEntryValue | null): PantryLocation | undefined =>
	pantryLocations.find((place) => place === value);

const text = (form: FormData, name: string) => String(form.get(name) ?? '').trim();
/** A typed number, with a point or a comma. Null when left blank, undefined when it isn't one. */
export function typedNumber(value: string) {
	if (!value) return null;
	const number = Number(value.replace(',', '.'));
	return Number.isFinite(number) && number >= 0 ? number : undefined;
}
const day = (value: string) => (/^\d{4}-\d{2}-\d{2}$/.test(value) ? value : null);

const refused = (problem: ActionProblem) => ({
	message:
		problem.status === 409 && problem.error._tag === 'CoachConflictError'
			? problem.message
			: problem.status < 500
				? problem.message
				: "Couldn't save. Try again."
});

export async function changeItem(event: RequestEvent) {
	const form = await event.request.formData();
	const id = text(form, 'id');
	const version = Number(form.get('version')) || 0;
	const request = requestIdOf(form);
	const what = text(form, 'do');
	const have = typedNumber(text(form, 'have'));
	const call = (name: Parameters<typeof invokeAction>[0], input: Record<string, unknown>) =>
		runAction(
			event,
			Effect.map(
				invokeAction(name, { id, ...input, ...request }, { context: owner }),
				(result) => ({
					item: result.item as PantryItem,
					message: result.message ?? ''
				})
			),
			{ redirectTo: () => itemPage(id), failure: refused }
		);
	switch (what) {
		case 'less':
			return call('use_pantry_item', { kind: 'used', amount: 1 });
		case 'more':
			return call('set_pantry_amount', { version, quantity: (have ?? 0) + 1 });
		case 'gone':
			return call('use_pantry_item', { kind: 'used' });
		case 'threwOut':
			return call('use_pantry_item', { kind: 'threwOut' });
		case 'half':
			if (!have) return fail(422, { message: 'Enter how much there is.' });
			return call('set_pantry_amount', { version, quantity: have / 2, approximate: true });
		case 'there':
			return call('check_pantry_item', {});
		case 'open':
			return call('update_pantry_item', { version, openedOn: today() });
		case 'amount': {
			const quantity = typedNumber(text(form, 'quantity'));
			if (quantity === undefined) return fail(422, { message: 'Enter an amount, like 1.5.' });
			const unit = text(form, 'unit');
			return call('set_pantry_amount', {
				version,
				quantity,
				approximate: form.has('approximate'),
				...(unit ? { unit } : {})
			});
		}
		case 'details': {
			const each = typedNumber(text(form, 'eachAmount'));
			const eachUnit = text(form, 'eachUnit');
			if (each === undefined || (each && !eachUnit))
				return fail(422, { message: 'Enter what one holds with its unit, like 400 g.' });
			return call('update_pantry_item', {
				version,
				name: text(form, 'name'),
				expiresOn: day(text(form, 'expiresOn')),
				openedOn: day(text(form, 'openedOn')),
				...(form.has('eachAmount') ? { each: each ? { amount: each, unit: eachUnit } : null } : {})
			});
		}
	}
	const place = placeOf(what);
	if (place) return call('update_pantry_item', { version, location: place });
	return fail(422, { message: 'Reload and try again.' });
}

export async function undoItemChange(event: RequestEvent) {
	const form = await event.request.formData();
	const change = Number(form.get('event')) || 0;
	return runAction(
		event,
		Effect.map(
			invokeAction(
				'undo_pantry_change',
				{ event: change, ...requestIdOf(form) },
				{ context: owner }
			),
			(result) => ({ item: result.item as PantryItem, message: result.message ?? '' })
		),
		{ redirectTo: ({ item }) => itemPage(item.id), failure: refused }
	);
}

/** How many a recipe feeds: the press is the owner saying it. Empty takes the answer back. */
export async function sayServings(event: RequestEvent, back: () => string) {
	const form = await event.request.formData();
	const said = text(form, 'servings');
	const servings = said ? Number(said) : null;
	if (servings !== null && (!Number.isInteger(servings) || servings < 1 || servings > 1000))
		return fail(422, { message: 'Enter a whole number from 1 to 1,000.' });
	return runAction(
		event,
		Effect.map(
			invokeAction(
				'set_recipe_servings',
				{ recipeId: text(form, 'recipeId'), servings },
				{ context: owner, confirmed: true }
			),
			(result) => ({ message: result.message ?? '' })
		),
		{
			redirectTo: back,
			failure: (problem) => ({
				message:
					problem.status === 409
						? 'The recipe changed meanwhile. Try again.'
						: refused(problem).message
			})
		}
	);
}

/** What ran out goes on the shopping list, when the owner says so. */
export async function listRanOut(event: RequestEvent) {
	const form = await event.request.formData();
	return runAction(
		event,
		Effect.map(
			invokeAction(
				'add_shopping_item',
				{ name: text(form, 'name').slice(0, 120), ranOut: true, ...requestIdOf(form) },
				{ context: owner }
			),
			(result) => ({ listed: String(result.id), message: result.message ?? '' })
		),
		{ redirectTo: () => '/food/shopping', failure: refused }
	);
}

/** `HowMuch.svelte`: a share of all of it, or so many of so many portions. */
export const HowMuchForm = Schema.Struct({ share: textField, had: textField, of: textField });

type Eaten = { share?: number; servingsEaten?: number; feeds?: number };

/**
 * How much of a dish they ate; nothing when they didn't say. Only who had one portion says with it
 * how many it feeds: 3 of 8 slices doesn't make a slice a dinner.
 */
export function howMuch({
	share,
	had,
	of
}: typeof HowMuchForm.Type): Effect.Effect<Eaten, CoachValidationError> {
	const refuse = (message: string) =>
		Effect.fail(new CoachValidationError({ message, fields: { share: message } }));
	if (share) {
		const said = Number(share);
		return said > 0 && said <= 1
			? Effect.succeed({ share: said })
			: refuse('Say how much of it you ate, up to all of it.');
	}
	if (!of.trim()) return Effect.succeed({});
	const [some, all] = [typedNumber(had.trim()), typedNumber(of.trim())];
	if (!some || !all || all > 100) return refuse('Enter both numbers, like 1 of 4 portions.');
	if (some > all) return refuse("You can't have eaten more portions than it made.");
	return Effect.succeed(some === 1 ? { servingsEaten: 1, feeds: all } : { share: some / all });
}
