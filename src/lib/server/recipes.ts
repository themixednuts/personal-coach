import { Effect } from 'effect';
import type { Meal } from '#lib/recipes.js';
import { Library } from './contracts/food.js';
import { Dishes, ImportedRecipe, RecipeDetail, SuggestPage } from './contracts/recipes.js';
import { exec, get, segment, send } from './effect/http.js';

/** Recipe photos are cached by the API and served to the browser through our proxy. */
export const proxied = <T extends { imageUrl: string | null }>(r: T): T => ({
	...r,
	imageUrl: r.imageUrl?.startsWith('/v1/recipes/')
		? r.imageUrl.replace('/v1/recipes/', '/food/recipes/')
		: r.imageUrl
});

/** Where most recipes come from. Null once they are here, or when it is switched off. */
export const readRecipeSource = get('/v1/library', Library).pipe(
	Effect.map(({ sources }) => {
		const source = sources.find((s) => s.id === 'themealdb');
		if (!source?.enabled || source.status === 'succeeded' || source.itemCount) return null;
		return { status: source.status, done: source.done, total: source.total };
	})
);
export type RecipeSource = Effect.Success<typeof readRecipeSource>;

export type SuggestOptions = {
	meal?: Meal | 'any' | null;
	cookNow?: boolean;
	maxMinutes?: number | null;
	/** Foods to use up, by the pantry's `foodKey`: the dishes that need most of them first. */
	uses?: readonly string[];
	q?: string;
	limit?: number;
	offset?: number;
};

/**
 * A short, ranked page of dishes for a meal (`/v1/recipes/suggest`). The server picks the meal
 * from its clock when none is given.
 */
export function suggest(options: SuggestOptions) {
	const query = new URLSearchParams();
	if (options.meal) query.set('meal', options.meal);
	if (options.cookNow) query.set('cookNow', 'true');
	if (options.maxMinutes) query.set('maxMinutes', String(options.maxMinutes));
	if (options.uses?.length) query.set('uses', options.uses.join(','));
	if (options.q) query.set('q', options.q);
	query.set('limit', String(options.limit ?? 6));
	if (options.offset) query.set('offset', String(options.offset));
	return get(`/v1/recipes/suggest?${query}`, SuggestPage).pipe(
		Effect.map((page) => ({ ...page, items: page.items.map(proxied) }))
	);
}

/** Dishes matching a search, with their variations. */
export const searchDishes = (q: string) =>
	get(`/v1/recipes/dishes?q=${encodeURIComponent(q)}`, Dishes).pipe(
		Effect.map((page) => page.items)
	);

const recipePath = (id: string, suffix = '') => `/v1/recipes/${segment(id)}${suffix}`;

/** One recipe. Unknown or deleted is a 404. */
export const readRecipe = (id: string) =>
	get(recipePath(id), RecipeDetail).pipe(Effect.map(proxied));

/** How many it feeds, as the owner says; null is not known. 409 when the recipe changed meanwhile. */
export const setServings = (id: string, version: number, servings: number | null) =>
	exec('PATCH', recipePath(id), { version, servings });

/** Built-in recipes answer 403. */
export const removeRecipe = (id: string) => exec('DELETE', recipePath(id));

export const restoreRecipe = (id: string) => exec('POST', recipePath(id, '/restore'));

/** Imports a page's recipe; 422 when there is none, 502 when the site can't be reached. */
export const importRecipe = (input: { requestId: string; url: string }) =>
	send('POST', '/v1/recipes/import', input, ImportedRecipe);
