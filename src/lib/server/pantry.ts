import {
	EatenLeftovers,
	MealSource,
	Pantry,
	PantryBought,
	PantryHistory,
	PantryItem,
	PantryPast,
	pantryLocations
} from './contracts/food.js';
import { exec, get, segment, send } from './effect/http.js';

export {
	pantryLocations,
	type BoughtItem,
	type PantryEvent,
	type PantryItem,
	type PastItem
} from './contracts/food.js';
export type PantryLocation = (typeof pantryLocations)[number];

/** Every batch in the kitchen, and those that ran out: soonest expiry first. */
export const listPantry = get('/v1/pantry', Pantry);

/** The same, with those that were removed. */
export const listEveryItem = get('/v1/pantry?includeDeleted=true', Pantry);

/** What was added before, to add again. */
export const pastItems = get('/v1/pantry/past', PantryPast);

/** Groceries itemised in Money that haven't been put away. */
export const boughtItems = get('/v1/pantry/bought', PantryBought);

export type NewPantryItem = {
	requestId: string;
	/** Left out, where that food was kept last. */
	location?: PantryLocation;
	barcode?: string;
	name?: string;
	/** Left out when it isn't known how much. */
	quantity?: number;
	unit?: string;
	expiresOn?: string;
	/** What was paid (Wave 2A). `amount`/`unit` default to the quantity and unit added. */
	price?: { cents: number; amount?: number; unit?: string };
};

/** The server resolves a barcode to a product; a missing unit or name is a 422. */
export const addPantryItem = (input: NewPantryItem) =>
	send('POST', '/v1/pantry', input, PantryItem);

/** Several at once, as typed ("2 cans black beans"). One that can't be read is a 422 and adds none. */
export const addPantryLines = (input: {
	requestId: string;
	lines: readonly string[];
	location?: PantryLocation;
}) => send('POST', '/v1/pantry/lines', input, Pantry);

const itemPath = (id: string, suffix = '') => `/v1/pantry/${segment(id)}${suffix}`;

export type PantryChanges = {
	version: number;
	name?: string;
	/** Null when there is some, but not how much. */
	quantity?: number | null;
	approximate?: boolean;
	unit?: string;
	each?: { amount: number; unit: string } | null;
	location?: PantryLocation;
	expiresOn?: string | null;
	openedOn?: string | null;
};

/** A stale version is a 409. */
export const updatePantryItem = (id: string, changes: PantryChanges) =>
	send('PATCH', itemPath(id), changes, PantryItem);

/** Some of it, or all of it without an amount. */
export const consumePantryItem = (
	id: string,
	input: { requestId: string; amount?: number; unit?: string; kind: 'used' | 'threwOut' }
) => send('POST', itemPath(id, '/consume'), input, PantryItem);

export const checkPantryItem = (id: string, requestId: string) =>
	send('POST', itemPath(id, '/check'), { requestId }, PantryItem);

/** `foodLogged` is false when the recipe's nutrition isn't known. */
export const eatLeftovers = (
	id: string,
	input: { requestId: string; servings: number; day?: string }
) => send('POST', itemPath(id, '/eat'), input, EatenLeftovers);

/** The leftovers eaten in one meal; 404 once they were put back. */
export const mealSource = (requestId: string) =>
	get(`/v1/pantry/meals/${segment(requestId)}`, MealSource);

/** Every change to a batch, newest first. */
export const pantryHistory = (id: string) => get(itemPath(id, '/history'), PantryHistory);

/** Takes one change back; 409 with the reason when something later settled it. */
export const undoPantryChange = (event: number, requestId: string) =>
	send('POST', `/v1/pantry/events/${event}/undo`, { requestId }, PantryItem);

export const removePantryItem = (id: string) => exec('DELETE', itemPath(id));

export const restorePantryItem = (id: string) => exec('POST', itemPath(id, '/restore'));

/** The price paid for an item added without one; 409 when it already has a price. */
export const setPantryPrice = (
	id: string,
	input: { requestId: string; cents: number; amount?: number; unit?: string }
) => send('POST', itemPath(id, '/price'), input, PantryItem);
