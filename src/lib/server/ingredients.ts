/**
 * Ingredient matches and the USDA FoodData Central sources (Wave 2A). The USDA sources start off;
 * nothing loads until the owner turns one on. Every ingredient decision is the owner's.
 */
import { Effect } from 'effect';
import { IngredientDetail, IngredientPage, Library } from './contracts/food.js';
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
