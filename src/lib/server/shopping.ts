import { AddedLines, ShoppingLine, ShoppingList } from './contracts/food.js';
import { exec, get, segment, send } from './effect/http.js';
import type { PantryLocation } from './pantry.js';

export type { ShoppingLine } from './contracts/food.js';

/** Open lines, oldest first, then those ticked in the last day. */
export const readShopping = get('/v1/shopping', ShoppingList);

const linePath = (id: string, suffix = '') => `/v1/shopping/${segment(id)}${suffix}`;

export const addShopping = (input: {
	requestId: string;
	name: string;
	quantity?: number;
	unit?: string;
	reason: 'ranOut' | 'manual';
}) => send('POST', '/v1/shopping', input, ShoppingLine);

/** Adds what the recipe is missing; lines it added before follow what is missing now. */
export const addMissing = (recipeId: string) =>
	send('POST', `/v1/shopping/recipes/${segment(recipeId)}`, undefined, AddedLines);

/** With a location, what was bought also goes in the kitchen. */
export const tickShopping = (id: string, location?: PantryLocation) =>
	send('POST', linePath(id, '/tick'), location ? { location } : {}, ShoppingLine);

/** What ticking put in the kitchen comes out again, unless some of it was used. */
export const untickShopping = (id: string) =>
	send('POST', linePath(id, '/untick'), undefined, ShoppingLine);

export const removeShopping = (id: string) => exec('DELETE', linePath(id));

export const restoreShopping = (id: string) => exec('POST', linePath(id, '/restore'));
