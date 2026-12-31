import { fail } from '@sveltejs/kit';
import { Effect, Schema } from 'effect';
import { foods } from '#lib/kitchen/shelf.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { decodeRequest } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { today } from '#lib/server/nutrition.js';
import { listPantry } from '#lib/server/pantry.js';
import { importRecipe, readRecipeSource, restoreRecipe, suggest } from '#lib/server/recipes.js';
import { readSetup } from '#lib/server/setup.js';
import { readStaples } from '#lib/server/preferences.js';
import { meals } from '#lib/recipes.js';
import type { Actions, PageServerLoad } from './$types.js';

/** What to cook: a short ranked page from `/v1/recipes/suggest`, never the whole library. */
export const load: PageServerLoad = async (event) => {
	const { url, depends } = event;
	depends('coach:kitchen');
	const meal = meals.find((m) => m === url.searchParams.get('meal')) ?? null;
	const cookNow = url.searchParams.get('now') === '1';
	const quick = url.searchParams.get('quick') === '30' ? 30 : null;
	/** Only dishes that use this food (its `foodKey`). */
	const uses = (url.searchParams.get('uses') ?? '').slice(0, 80) || null;
	const offset = Math.max(0, Math.min(500, Number(url.searchParams.get('from')) || 0));
	// Null renders each part's "unavailable" state; drift still fails loudly.
	const [suggestions, pantry, staples, setup, source] = await runLoad(
		event,
		Effect.all(
			[
				whenAvailable(
					suggest({
						// A food in hand goes in any meal.
						meal: meal ?? (uses ? 'any' : null),
						uses: uses ? [uses] : [],
						cookNow,
						maxMinutes: quick,
						offset,
						limit: 8
					})
				),
				whenAvailable(listPantry),
				whenAvailable(readStaples),
				whenAvailable(readSetup),
				whenAvailable(readRecipeSource)
			],
			{ concurrency: 'unbounded' }
		)
	);
	const open = (topic: string) =>
		setup?.questions.some((q) => q.topic === topic && q.state === 'open') ?? false;
	return {
		today: today(),
		requestId: crypto.randomUUID(),
		pantryCount: pantry ? foods(pantry).length : null,
		staples,
		suggestions,
		source,
		/** Nobody has asked yet what to leave out. */
		askFoods: open('avoidFoods'),
		/** One question at a time: this one once the other has its answer. */
		askSupplements: !open('avoidFoods') && open('supplements'),
		filters: { meal, cookNow, quick, offset, uses },
		/** What the pantry calls it. */
		usesName: uses && (pantry?.find((item) => item.foodKey === uses)?.name ?? uses)
	};
};

const RestoreForm = Schema.Struct({ id: Schema.NonEmptyString });

export const actions: Actions = {
	import: async (event) => {
		const form = await event.request.formData();
		const link = String(form.get('url') ?? '').trim();
		if (!/^https?:\/\/\S+$/i.test(link))
			return fail(422, {
				import: { url: link, message: 'Paste a web address that starts with https://' }
			});
		const requestId = String(form.get('requestId') ?? '') || crypto.randomUUID();
		return runAction(event, importRecipe({ requestId, url: link }), {
			redirectTo: (recipe) => `/food/recipes/${encodeURIComponent(recipe.id)}`,
			redirectEnhanced: true,
			failure: (problem) => ({
				import: {
					url: link,
					message:
						problem.status === 422
							? problem.message || 'No recipe found on that page.'
							: problem.error._tag === 'CoachHttpError' && problem.error.status === 502
								? "Couldn't reach that site. Try again."
								: "Couldn't import the recipe. Try again."
				}
			})
		});
	},

	restoreRecipe: (event) =>
		runAction(
			event,
			Effect.flatMap(decodeRequest(RestoreForm)(event.request), (form) => restoreRecipe(form.id)),
			{
				redirectTo: () => '/food/cook',
				redirectEnhanced: true,
				failure: () => ({ message: "Couldn't restore the recipe." })
			}
		)
};
