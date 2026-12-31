import { Effect } from 'effect';
import {
	AddedLines,
	ShoppingLine,
	ShoppingList,
	type ShoppingLine as Listed
} from './contracts/food.js';
import { whenAvailable } from './effect/errors.js';
import { exec, get, segment, send } from './effect/http.js';
import { pastItems, type PantryLocation } from './pantry.js';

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

/** Where a food is kept that wasn't here before. */
const keptIn: Partial<Record<Listed['aisle'], PantryLocation>> = {
	produce: 'fridge',
	meat: 'fridge',
	dairy: 'fridge',
	frozen: 'freezer'
};

/**
 * Where what is bought goes: where it was kept last. What the owner typed and never had here
 * ("Paper towels") goes nowhere.
 */
export const goesTo = (line: Listed, last: PantryLocation | undefined) =>
	last ?? (line.reason === 'manual' ? null : (keptIn[line.aisle] ?? 'pantry'));

export const placeOfLine = (id: string) =>
	Effect.map(
		Effect.all([readShopping, whenAvailable(pastItems)], { concurrency: 'unbounded' }),
		([lines, past]) => {
			const line = lines.find((one) => one.id === id);
			const last = past?.find((item) => item.foodKey === line?.foodKey);
			return (line && goesTo(line, last?.location)) ?? undefined;
		}
	);

/** With a location, what was bought also goes in the kitchen. */
export const tickShopping = (id: string, location?: PantryLocation) =>
	send('POST', linePath(id, '/tick'), location ? { location } : {}, ShoppingLine);

/** What ticking put in the kitchen comes out again, unless some of it was used. */
export const untickShopping = (id: string) =>
	send('POST', linePath(id, '/untick'), undefined, ShoppingLine);

export const removeShopping = (id: string) => exec('DELETE', linePath(id));

export const restoreShopping = (id: string) => exec('POST', linePath(id, '/restore'));
