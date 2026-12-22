import { error, fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { readIngredient, readLibrary, usdaSources } from '#lib/server/ingredients.js';
import type { Actions, PageServerLoad } from './$types.js';

const validId = (id: string) => /^[a-z0-9-]{1,120}$/.test(id);

/** One ingredient: its USDA food, the candidates (never applied without the owner), the rejected. */
export const load: PageServerLoad = async (event) => {
	if (!validId(event.params.id)) error(404, 'Ingredient not found.');
	const [ingredient, library] = await runLoad(
		event,
		Effect.all([readIngredient(event.params.id), whenAvailable(readLibrary)], {
			concurrency: 'unbounded'
		}),
		{
			notFound: 'Ingredient not found.',
			unavailable: 'Ingredient matches are unavailable. Reload to try again.'
		}
	);
	const usdaOn = (library?.sources ?? []).some(
		(s) => (usdaSources as readonly string[]).includes(s.id) && s.enabled
	);
	return { ingredient, usdaOn, requestId: crypto.randomUUID() };
};

const decide = (name: 'link_ingredient_food' | 'reject_ingredient_food') =>
	(async (event) => {
		const form = await event.request.formData();
		const fdcId = Number(form.get('fdcId'));
		const ingredientId = event.params.id;
		if (!Number.isInteger(fdcId) || fdcId <= 0) return fail(422, { message: 'Choose a food.' });
		return runAction(
			event,
			Effect.map(
				invokeAction(name, { ingredientId, fdcId, ...requestIdOf(form) }, { context: owner }),
				(r) => ({
					message: String(r.message ?? 'Saved.')
				})
			),
			{
				redirectTo: () => `/food/ingredients/${encodeURIComponent(ingredientId)}`,
				failure: (problem) => ({
					message:
						problem.status === 422 || problem.status === 404
							? problem.message
							: "Couldn't save. Try again."
				})
			}
		);
	}) satisfies Actions[string];

export const actions: Actions = {
	/** "Use this USDA food". */
	use: decide('link_ingredient_food'),
	/** "Not this food": unlinked if linked, never offered again. */
	reject: decide('reject_ingredient_food')
};
