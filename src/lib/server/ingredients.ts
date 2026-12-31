/**
 * Ingredient matches and the USDA FoodData Central sources (Wave 2A). The USDA sources start off;
 * nothing loads until the owner turns one on. Every ingredient decision is the owner's.
 */
import { Effect } from 'effect';
import { IngredientDetail, IngredientPage, Library, type LibrarySource } from './contracts/food.js';
import { exec, get, segment, send } from './effect/http.js';

export type { FdcFood, IngredientDetail, LibrarySource } from './contracts/food.js';

export const usdaSources = ['fdcFoundation', 'fdcSrLegacy'] as const;
export type UsdaSource = (typeof usdaSources)[number];

export const readLibrary = get('/v1/library', Library);

/** Turns a USDA source on and starts its load (a download on the owner's server). */
export const loadUsdaSource = (source: UsdaSource, version: number, requestId: string) =>
	Effect.andThen(
		exec('PATCH', `/v1/library/sources/${source}`, { version, enabled: true }),
		exec('POST', '/v1/library/refresh', { requestId, sources: [source] })
	);

/**
 * The USDA foods as one thing to have: protein and calories of recipes come from them. Null once
 * they are here.
 */
export const foodList = (sources: readonly LibrarySource[]) => {
	const all = sources.filter((source) => usdaSources.some((id) => id === source.id));
	const lacking = all.filter((source) => source.status !== 'succeeded' && !source.itemCount);
	if (!lacking.length) return null;
	const sum = (values: (number | null)[]) => values.reduce<number>((a, b) => a + (b ?? 0), 0);
	const counted = all.filter((source) => source.phase === 'foods');
	return {
		running: lacking.some((source) => source.status === 'running'),
		failed: lacking.some((source) => source.status === 'failed'),
		megabytes: Math.round(sum(lacking.map((source) => source.megabytes))) || null,
		/** Foods read, once the download is here. */
		done: sum(counted.map((source) => source.done)),
		total: sum(counted.map((source) => source.total)) || null
	};
};
export type FoodList = ReturnType<typeof foodList>;

export const readFoodList = Effect.map(readLibrary, ({ sources }) => foodList(sources));

/** Turns the USDA lists on and gets the ones that aren't here. */
export const getFoodList = (requestId: string) =>
	Effect.gen(function* () {
		const { sources } = yield* readLibrary;
		const lacking = sources.filter(
			(source) => usdaSources.some((id) => id === source.id) && source.status !== 'succeeded'
		);
		for (const { id, version, enabled } of lacking)
			if (!enabled) yield* exec('PATCH', `/v1/library/sources/${id}`, { version, enabled: true });
		if (lacking.length)
			yield* exec('POST', '/v1/library/refresh', {
				requestId,
				sources: lacking.map((source) => source.id)
			});
	});

/** Gets a source that is on already. */
export const loadSource = (source: string, requestId: string) =>
	exec('POST', '/v1/library/refresh', { requestId, sources: [source] });

export type IngredientStatus = 'all' | 'linked' | 'unlinked' | 'owner';

export const listIngredients = (status: IngredientStatus, q: string, offset = 0, limit = 30) => {
	const query = new URLSearchParams({ status, limit: String(limit), offset: String(offset) });
	if (q) query.set('q', q);
	return get(`/v1/ingredients?${query}`, IngredientPage);
};

export const readIngredient = (id: string) =>
	get(`/v1/ingredients/${segment(id)}`, IngredientDetail);

/** "Use this USDA food". */
export const linkIngredient = (id: string, fdcId: number) =>
	send('PUT', `/v1/ingredients/${segment(id)}/fdc`, { fdcId }, IngredientDetail);

/** "Not this food": unlinks it if linked; it is never offered again. */
export const rejectIngredientFood = (id: string, fdcId: number) =>
	send(
		'PUT',
		`/v1/ingredients/${segment(id)}/fdc/rejections/${fdcId}`,
		undefined,
		IngredientDetail
	);
