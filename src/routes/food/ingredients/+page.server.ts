import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import {
	listIngredients,
	readLibrary,
	usdaSources,
	type IngredientStatus,
	type UsdaSource
} from '#lib/server/ingredients.js';
import type { Actions, PageServerLoad } from './$types.js';

const statuses: IngredientStatus[] = ['unlinked', 'linked', 'owner', 'all'];
const pageSize = 30;

/**
 * Ingredient matches (Wave 2A): which USDA FoodData Central food each recipe ingredient uses, so
 * recipes can compute their nutrition. The USDA datasets start off; their state is shown as it
 * is, and nothing loads until the owner turns one on.
 */
export const load: PageServerLoad = async (event) => {
	const { url } = event;
	const asked = url.searchParams.get('status');
	const status = statuses.find((s) => s === asked) ?? 'unlinked';
	const q = (url.searchParams.get('q') ?? '').trim().slice(0, 80);
	const offset = Math.max(0, Math.min(10_000, Number(url.searchParams.get('from')) || 0));
	const [library, page] = await runLoad(
		event,
		Effect.all([whenAvailable(readLibrary), listIngredients(status, q, offset, pageSize)], {
			concurrency: 'unbounded'
		}),
		{ unavailable: 'Ingredient matches are unavailable. Reload to try again.' }
	);
	const usda = (library?.sources ?? []).filter((s) =>
		(usdaSources as readonly string[]).includes(s.id)
	);
	return {
		status,
		q,
		offset,
		pageSize,
		page,
		usda,
		libraryKnown: library !== null,
		requestId: crypto.randomUUID()
	};
};

export const actions: Actions = {
	/** Turns a USDA dataset on and loads it (a download on the coach server). The press is the confirmation. */
	load: async (event) => {
		const form = await event.request.formData();
		const source = String(form.get('source') ?? '');
		if (!(usdaSources as readonly string[]).includes(source))
			return fail(422, { message: 'Choose a USDA dataset.' });
		return runAction(
			event,
			Effect.as(
				invokeAction(
					'load_usda_source',
					{
						source: source as UsdaSource,
						version: Number(form.get('version')) || 0,
						...requestIdOf(form)
					},
					{ context: owner, confirmed: true }
				),
				{ loading: source }
			),
			{
				redirectTo: () => '/food/ingredients',
				failure: (problem) => ({
					message:
						problem.status === 409
							? 'The library changed elsewhere. Showing the latest.'
							: problem.status === 422
								? problem.message
								: "Couldn't start the load. Try again."
				})
			}
		);
	}
};
