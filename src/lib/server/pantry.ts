import { Pantry, PantryItem, pantryLocations } from './contracts/food.js';
import { exec, get, segment, send } from './effect/http.js';

export { pantryLocations, type PantryItem } from './contracts/food.js';
export type PantryLocation = (typeof pantryLocations)[number];

/** Soonest expiry first. */
export const listPantry = get('/v1/pantry', Pantry);

export type NewPantryItem = {
	requestId: string;
	location: PantryLocation;
	barcode?: string;
	name?: string;
	quantity?: number;
	unit?: string;
	expiresOn?: string;
	/** What was paid (Wave 2A). `amount`/`unit` default to the quantity and unit added. */
	price?: { cents: number; amount?: number; unit?: string };
};

/** The server resolves a barcode to a product; a missing unit or name is a 422. */
export const addPantryItem = (input: NewPantryItem) =>
	send('POST', '/v1/pantry', input, PantryItem);

const itemPath = (id: string, suffix = '') => `/v1/pantry/${segment(id)}${suffix}`;

/** A stale version is a 409. */
export const updatePantryItem = (
	id: string,
	changes: { version: number; quantity?: number; location?: PantryLocation }
) => send('PATCH', itemPath(id), changes, PantryItem);

export const removePantryItem = (id: string) => exec('DELETE', itemPath(id));

export const restorePantryItem = (id: string) => exec('POST', itemPath(id, '/restore'));

/** The price paid for an item added without one; 409 when it already has a price. */
export const setPantryPrice = (
	id: string,
	input: { requestId: string; cents: number; amount?: number; unit?: string }
) => send('POST', itemPath(id, '/price'), input, PantryItem);
