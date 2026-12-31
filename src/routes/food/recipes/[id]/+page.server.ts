import { error, fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { readCookRecipe } from '#lib/server/cooking.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { allowDish, readRefused, refuseDish } from '#lib/server/dinners.js';
import { readRecipe, removeRecipe, setServings, suggest } from '#lib/server/recipes.js';
import type { Actions, PageServerLoad } from './$types.js';

const validId = (id: string) => /^[a-z0-9_-]{1,120}$/i.test(id);

export const load: PageServerLoad = async (event) => {
	const { params } = event;
	if (!validId(params.id)) error(404, 'Recipe not found.');
	const program = Effect.gen(function* () {
		const [recipe, cook] = yield* Effect.all(
			[
				readRecipe(params.id),
				// Cook mode covers every library recipe; null only when its cook document can't be read.
				whenAvailable(readCookRecipe(params.id, '1'))
			],
			{ concurrency: 'unbounded' }
		);
		// What's on hand, line by line, from the same matcher that ranks suggestions. Only when the
		// suggest search returns this exact variation; otherwise no marks are shown.
		// TODO(server): a per-recipe pantry state (the cook document, 9.1) would replace this lookup.
		const [page, refused] = yield* Effect.all(
			[
				whenAvailable(suggest({ meal: 'any', q: recipe.dishName || recipe.name, limit: 20 })),
				whenAvailable(readRefused)
			],
			{ concurrency: 'unbounded' }
		);
		const match = page?.items.find((s) => s.id === recipe.id) ?? null;
		return {
			recipe,
			/** The owner doesn't want it suggested. */
			refused: refused?.some((dish) => dish.dishId === recipe.dishId) ?? false,
			cookable: !!cook,
			/** The step its cook under way is at. */
			cookingStep: cook?.cook ? Math.min(cook.cook.step, Math.max(1, cook.stepCount)) : null,
			toBuy:
				cook?.ingredients.filter((i) => i.pantry.status === 'none' || i.pantry.status === 'short')
					.length ?? 0,
			breakdown: match?.breakdown ?? null
		};
	});
	return runLoad(event, program, {
		notFound: 'Recipe not found.',
		unavailable: 'Recipes unavailable. Reload to try again.'
	});
};

export const actions: Actions = {
	/** What it needs and the kitchen lacks goes on the shopping list; doing it again adds nothing. */
	toList: (event) =>
		runAction(
			event,
			Effect.map(
				invokeAction(
					'add_recipe_to_shopping',
					{ recipeId: event.params.id },
					{ context: owner, confirmed: true }
				),
				(result) => ({ message: result.message ?? '' })
			),
			{
				redirectTo: () => '/food/shopping',
				failure: () => ({ message: "Couldn't add to your shopping list. Try again." })
			}
		),
	/** A recipe that doesn't say how many it feeds: the owner does. */
	serves: async (event) => {
		const form = await event.request.formData();
		const servings = Number(form.get('servings'));
		if (!Number.isInteger(servings) || servings < 1 || servings > 1000)
			return fail(422, { message: 'Enter a whole number of servings.' });
		return runAction(
			event,
			Effect.as(setServings(event.params.id, Number(form.get('version')), servings), {
				saved: true as const
			}),
			{
				redirectTo: () => `/food/recipes/${encodeURIComponent(event.params.id)}`,
				failure: (problem) => ({
					message:
						problem.status === 409
							? 'The recipe changed meanwhile. Reload and try again.'
							: "Couldn't save. Try again."
				})
			}
		);
	},
	/** Never suggest this dish, or do again. */
	refuse: async (event) => {
		const form = await event.request.formData();
		const dishId = String(form.get('dishId') ?? '');
		const again = form.get('again') === '1';
		return runAction(
			event,
			Effect.as(again ? allowDish(dishId) : refuseDish(dishId), { saved: true as const }),
			{
				redirectTo: () => `/food/recipes/${encodeURIComponent(event.params.id)}`,
				failure: () => ({ message: "Couldn't save. Try again." })
			}
		);
	},
	delete: (event) => {
		const { params } = event;
		if (!validId(params.id)) error(404, 'Recipe not found.');
		return runAction(event, removeRecipe(params.id), {
			redirectTo: () => `/food/cook?deleted=${encodeURIComponent(params.id)}`,
			redirectEnhanced: true,
			failure: (problem) => ({
				message:
					problem.status === 403
						? 'Built-in recipes stay in the library.'
						: "Couldn't delete the recipe. Try again."
			})
		});
	}
};
