import { error, fail } from '@sveltejs/kit';
import { Effect, Schema } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { isGone } from '#lib/kitchen/shelf.js';
import { CookTimer } from '#lib/server/contracts/recipes.js';
import {
	abandonCook,
	correctCook,
	moveCook,
	readCook,
	readCookRecipe,
	type Cook
} from '#lib/server/cooking.js';
import { CoachValidationError, whenAvailable } from '#lib/server/effect/errors.js';
import { decodeRequest, requestIdOf, textField } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import {
	howMuch,
	HowMuchForm,
	listRanOut,
	placeOf,
	sayServings,
	typedNumber
} from '#lib/server/kitchen-forms.js';
import { listEveryItem } from '#lib/server/pantry.js';
import { readShopping } from '#lib/server/shopping.js';
import type { Actions, PageServerLoad } from './$types.js';

const valid = (id: string) => /^[a-z0-9_-]{1,120}$/i.test(id);
const unavailable = "Couldn't save. Try again.";

/** A finished cook as its receipt shows it: with its leftovers, and what it used up. */
const finished = (id: string) =>
	Effect.gen(function* () {
		const [cook, items, shopping] = yield* Effect.all(
			[readCook(id), listEveryItem, whenAvailable(readShopping)],
			{ concurrency: 'unbounded' }
		);
		return {
			cook,
			leftovers: items.filter((item) => item.cookId === id && item.deletedAt === null),
			ranOut: usedUp(cook, items, new Set(shopping?.flatMap((l) => (l.tickedAt ? [] : l.foodKey))))
		};
	});

function usedUp(
	cook: Cook,
	items: Effect.Success<typeof listEveryItem>,
	listed: ReadonlySet<string>
) {
	const foods = new Map<string, { name: string; listed: boolean }>();
	for (const { itemId } of cook.receipt?.pantryDeducted ?? []) {
		const item = items.find((other) => other.id === itemId);
		if (!item || !isGone(item)) continue;
		const { foodKey } = item;
		const more = items.some(
			(i) => i.foodKey === foodKey && !i.cookId && !i.deletedAt && !isGone(i)
		);
		if (foodKey && !more) foods.set(foodKey, { name: item.name, listed: listed.has(foodKey) });
	}
	return [...foods.values()];
}

export const load: PageServerLoad = async (event) => {
	const { params, url } = event;
	event.depends('coach:kitchen');
	const step = url.searchParams.get('step');
	const cookId = url.searchParams.get('cook');
	if (!valid(params.id) || !/^(0|[1-9]\d{0,3})$/.test(step ?? '0') || (cookId && !valid(cookId)))
		error(404, 'Recipe not found.');
	const program = Effect.gen(function* () {
		const [first, done] = yield* Effect.all(
			[readCookRecipe(params.id, step ?? '0'), cookId ? finished(cookId) : Effect.succeed(null)],
			{ concurrency: 'unbounded' }
		);
		// Without a step in the address: what to gather, or where the cook under way is.
		const at = step ? null : first.cook?.step;
		// Behind a receipt, the steps keep the amounts that were made.
		const made = first.cook ? undefined : done?.cook.receipt?.scale;
		const recipe =
			(at && at <= first.stepCount) || (made && made !== first.scale)
				? yield* readCookRecipe(params.id, String(at ?? step ?? '0'), made)
				: first;
		return { recipe, done: done?.cook.receipt ? done : null, requestId: crypto.randomUUID() };
	});
	return runLoad(event, program, {
		notFound: 'Recipe not found.',
		unavailable: 'Recipes unavailable. Reload to try again.'
	});
};

const servingsMessage = 'Servings eaten must be between 0.05 and 50.';

/** The cook complete sheet: servings eaten ("1,5" reads as 1.5) and whether to deduct the pantry. */
const CompleteForm = Schema.Struct({
	/** Left out for a dish nobody says the servings of: then it is `HowMuchForm`'s. */
	servingsEaten: Schema.optionalKey(Schema.String),
	feeds: textField,
	...HowMuchForm.fields,
	requestId: textField,
	deductPantry: Schema.optionalKey(Schema.String),
	step: textField,
	/** How much of the recipe the page showed. */
	scale: Schema.optionalKey(Schema.FiniteFromString),
	/** Said after being asked: it was cooked a second time. */
	again: Schema.optionalKey(Schema.String)
});

const servings = (raw: string) => {
	const value = typedNumber(raw.trim());
	return value && value >= 0.05 && value <= 50
		? Effect.succeed(value)
		: Effect.fail(
				new CoachValidationError({
					message: servingsMessage,
					fields: { servingsEaten: servingsMessage }
				})
			);
};

/** How many portions it made. Left empty, nobody said. */
const feedsMessage = 'Enter how many portions it made, or leave it empty.';
const portions = (raw: string) => {
	const value = typedNumber(raw.trim());
	return value === null || (value && value >= 0.05 && value <= 100)
		? Effect.succeed(value ? { feeds: value } : {})
		: Effect.fail(
				new CoachValidationError({ message: feedsMessage, fields: { feeds: feedsMessage } })
			);
};

const AteForm = Schema.Struct({
	cook: textField,
	servingsEaten: Schema.optionalKey(Schema.String),
	feeds: textField,
	...HowMuchForm.fields
});

/** What was eaten: servings, or how much of all of it. */
const eatenOf = (form: typeof AteForm.Type | typeof CompleteForm.Type) =>
	Effect.gen(function* () {
		if (form.servingsEaten === undefined) return yield* howMuch(form);
		const servingsEaten = yield* servings(form.servingsEaten);
		return { servingsEaten, ...(yield* portions(form.feeds)) };
	});

/** One change to where the cook is: `progress.svelte.ts` sends them. */
const ProgressForm = Schema.Struct({
	requestId: Schema.String.check(Schema.isMinLength(8)),
	change: Schema.fromJsonString(
		Schema.Union([
			Schema.Struct({ step: Schema.Number }),
			Schema.Struct({ scale: Schema.Number }),
			Schema.Struct({ start: CookTimer }),
			Schema.Struct({ stop: Schema.String })
		])
	)
});

const MakeForm = Schema.Struct({
	requestId: Schema.String.check(Schema.isMinLength(8)),
	scale: Schema.FiniteFromString
});

/** Cook mode with a finished cook's receipt open, over the step it was at. */
const receiptHref = (recipeId: string, cookId: string, step = '') =>
	`/food/recipes/${encodeURIComponent(recipeId)}/cook?${/^[1-9]\d{0,3}$/.test(step) ? `step=${step}&` : ''}cook=${encodeURIComponent(cookId)}`;

/** The question to ask when the recipe was just cooked, from the refusal's own details. */
const Already = Schema.Struct({
	code: Schema.Literal('cookedAlready'),
	cookId: Schema.String,
	finishedAt: Schema.String
});
const isAlready = Schema.is(Already);

export const actions: Actions = {
	progress: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { requestId, change } = yield* decodeRequest(ProgressForm)(event.request);
				return { cook: yield* moveCook(event.params.id, requestId, change) };
			})
		),

	/** How much to make, without JavaScript. */
	make: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { requestId, scale } = yield* decodeRequest(MakeForm)(event.request);
				yield* moveCook(event.params.id, requestId, { scale });
				return { made: true as const };
			}),
			{ redirectTo: () => `/food/recipes/${encodeURIComponent(event.params.id)}/cook?step=0` }
		),

	/** How many it feeds, asked before the first step. */
	serves: (event) => {
		const { searchParams } = event.url;
		const step = /^\d{1,4}$/.exec(searchParams.get('step') ?? '')?.[0] ?? '0';
		return sayServings(
			event,
			() => `/food/recipes/${encodeURIComponent(event.params.id)}/cook?step=${step}`
		);
	},

	/** Leaves the cook under way and begins at the first step. */
	startOver: async (event) => {
		const id = String((await event.request.formData()).get('cook') ?? '');
		return runAction(event, Effect.as(abandonCook(id), { started: true as const }), {
			redirectTo: () => `/food/recipes/${encodeURIComponent(event.params.id)}/cook`,
			redirectEnhanced: true
		});
	},

	/** "I cooked this": food log when nutrition is known, pantry deduction. */
	complete: (event) => {
		const { params } = event;
		if (!valid(params.id)) error(404, 'Recipe not found.');
		let step = '';
		let answered: { share: string; had: string; of: string } | null = null;
		return runAction(
			event,
			Effect.gen(function* () {
				const form = yield* decodeRequest(CompleteForm)(event.request);
				step = form.step;
				answered = { share: form.share, had: form.had, of: form.of };
				const eaten = yield* eatenOf(form);
				// The complete sheet is where the owner confirms (servings, pantry): a confirm-tier action.
				const result = yield* invokeAction(
					'complete_recipe_cook',
					{
						recipeId: params.id,
						...eaten,
						deductPantry: form.deductPantry === 'on',
						...(form.scale === undefined ? {} : { scale: form.scale }),
						...(form.again ? { again: true } : {}),
						...(/^[0-9a-f-]{36}$/i.test(form.requestId) ? { requestId: form.requestId } : {})
					},
					{ context: owner, confirmed: true }
				);
				return { cook: (result.receipt as { id: string }).id };
			}),
			{
				redirectTo: ({ cook }) => receiptHref(params.id, cook, step),
				redirectEnhanced: true,
				failure: (problem) => {
					const details =
						problem.error._tag === 'CoachConflictError' ? problem.error.details : null;
					return {
						complete: {
							message:
								problem.status === 422 || problem.status === 409
									? problem.fields.servingsEaten
										? servingsMessage
										: problem.message
									: unavailable,
							already: isAlready(details)
								? { at: details.finishedAt, href: receiptHref(params.id, details.cookId, step) }
								: null,
							answered
						}
					};
				}
			}
		);
	},

	/** How much of it was eaten, or how many it made, put right. */
	ate: (event) => {
		let cook = '';
		return runAction(
			event,
			Effect.gen(function* () {
				const form = yield* decodeRequest(AteForm)(event.request);
				cook = form.cook;
				yield* correctCook(cook, yield* eatenOf(form));
				return { message: 'Changed in your diary.' };
			}),
			{
				redirectTo: () => receiptHref(event.params.id, cook),
				failure: (problem) => ({
					message: problem.status === 422 || problem.status === 409 ? problem.message : unavailable
				})
			}
		);
	},

	leftovers: async (event) => {
		const form = await event.request.formData();
		const cookId = String(form.get('cook') ?? '');
		const kept = typedNumber(String(form.get('servings') ?? '').trim());
		if (!kept) return fail(422, { message: 'Enter how many servings are left.' });
		return runAction(
			event,
			Effect.map(
				invokeAction(
					'keep_leftovers',
					{
						cookId,
						servings: kept,
						location: placeOf(form.get('location')) ?? 'fridge',
						...requestIdOf(form)
					},
					{ context: owner }
				),
				(result) => ({ item: result.item, message: result.message ?? '' })
			),
			{ redirectTo: () => receiptHref(event.params.id, cookId) }
		);
	},

	undo: async (event) => {
		const cookId = String((await event.request.formData()).get('cook') ?? '');
		return runAction(
			event,
			Effect.map(
				invokeAction('undo_recipe_cook', { cookId }, { context: owner, confirmed: true }),
				(result) => ({ message: result.message ?? '' })
			),
			{ redirectTo: () => receiptHref(event.params.id, cookId) }
		);
	},

	ranOut: listRanOut
};
