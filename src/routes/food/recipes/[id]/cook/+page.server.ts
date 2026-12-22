import { error } from '@sveltejs/kit';
import { Effect, Schema } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { readCookRecipe, type CookReceipt } from '#lib/server/cooking.js';
import { CoachValidationError } from '#lib/server/effect/errors.js';
import { decodeRequest, textField } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import type { Actions, PageServerLoad } from './$types.js';

const valid = (id: string) => /^[a-z0-9_-]{1,120}$/i.test(id);

export const load: PageServerLoad = async (event) => {
	const { params, url } = event;
	const step = url.searchParams.get('step') ?? '1';
	if (!valid(params.id) || !/^[1-9]\d{0,3}$/.test(step)) error(404, 'Recipe not found.');
	const recipe = await runLoad(event, readCookRecipe(params.id, step), {
		notFound: 'Recipe not found.',
		unavailable: 'Recipes unavailable. Reload to try again.'
	});
	return { recipe, requestId: crypto.randomUUID() };
};

const servingsMessage = 'Servings eaten must be between 0.05 and 50.';

/** The cook complete sheet: servings eaten ("1,5" reads as 1.5) and whether to deduct the pantry. */
const CompleteForm = Schema.Struct({
	servingsEaten: Schema.String.pipe(Schema.withDecodingDefaultKey(Effect.succeed('1'))),
	requestId: textField,
	deductPantry: Schema.optionalKey(Schema.String)
});

const servings = (raw: string) => {
	const value = Number(raw.replace(',', '.').trim());
	return Number.isFinite(value) && value >= 0.05 && value <= 50
		? Effect.succeed(value)
		: Effect.fail(
				new CoachValidationError({
					message: servingsMessage,
					fields: { servingsEaten: servingsMessage }
				})
			);
};

export const actions: Actions = {
	/** "I cooked this": food log when nutrition is known, pantry deduction. */
	complete: (event) => {
		const { params } = event;
		if (!valid(params.id)) error(404, 'Recipe not found.');
		return runAction(
			event,
			Effect.gen(function* () {
				const form = yield* decodeRequest(CompleteForm)(event.request);
				const servingsEaten = yield* servings(form.servingsEaten);
				// The complete sheet is where the owner confirms (servings, pantry): a confirm-tier action.
				const result = yield* invokeAction(
					'complete_recipe_cook',
					{
						recipeId: params.id,
						servingsEaten,
						deductPantry: form.deductPantry === 'on',
						...(/^[0-9a-f-]{36}$/i.test(form.requestId) ? { requestId: form.requestId } : {})
					},
					{ context: owner, confirmed: true }
				);
				return { receipt: result.receipt as CookReceipt };
			}),
			{
				failure: (problem) => ({
					complete: {
						message:
							problem.status === 422 || problem.status === 409
								? problem.fields.servingsEaten
									? servingsMessage
									: problem.message
								: "Couldn't save. Try again."
					}
				})
			}
		);
	}
};
