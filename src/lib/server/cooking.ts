import { Effect } from 'effect';
import { PantryItem } from './contracts/food.js';
import { Cook, CookReceipt, CookRecipe, OpenCook, type CookTimer } from './contracts/recipes.js';
import { exec, get, segment, send } from './effect/http.js';
import type { PantryLocation } from './pantry.js';

export type { Cook, CookReceipt, CookRecipe, CookTimer, OpenCook } from './contracts/recipes.js';

/** Cook mode's read model for any library recipe. An unknown recipe or step is a 404. */
export const readCookRecipe = (id: string, step: string, scale?: number) =>
	get(
		`/v1/cooking/recipes/${segment(id)}?step=${step}${scale === undefined ? '' : `&scale=${scale}`}`,
		CookRecipe
	);

/** The cook under way, or a new one: every tab of a recipe is in the same one. */
export const startCook = (recipeId: string, requestId: string) =>
	send('POST', `/v1/cooking/recipes/${segment(recipeId)}/start`, { requestId }, OpenCook);

const cookPath = (id: string, suffix = '') => `/v1/cooking/cooks/${segment(id)}${suffix}`;

/** Where the cook is. A stale version is a 409 whose `details` hold the cook as it now is. */
export const updateCook = (
	id: string,
	changes: { version: number; step?: number; timers?: readonly CookTimer[]; scale?: number }
) => send('PATCH', cookPath(id), changes, OpenCook);

export type CookChange =
	| { step: number }
	| { scale: number }
	| { start: CookTimer }
	| { stop: string };

/**
 * One change to the recipe's cook under way, which starts it if there is none. Two tabs changing
 * it at once both get their change in, and the same change again does nothing.
 */
export const moveCook = (recipeId: string, requestId: string, change: CookChange) =>
	startCook(recipeId, requestId).pipe(
		Effect.flatMap(({ id, version, timers }) => {
			if ('step' in change || 'scale' in change) return updateCook(id, { version, ...change });
			const of = 'start' in change ? change.start.id : change.stop;
			const others = timers.filter((timer) => timer.id !== of);
			return updateCook(id, {
				version,
				timers: 'start' in change ? [...others, change.start] : others
			});
		}),
		Effect.retry({
			times: 4,
			while: (e) => e._tag === 'CoachConflictError' && e.details?.version !== undefined
		})
	);

/** Stops a cook that wasn't finished. Nothing was taken yet. */
export const abandonCook = (id: string) => exec('POST', cookPath(id, '/abandon'));

/**
 * "I cooked this": logs food when the nutrition is known and takes the ingredients out of the
 * pantry. A 409 with the code `cookedAlready` when the recipe was just cooked and `again` isn't set.
 */
export const completeCook = (
	id: string,
	input: {
		requestId: string;
		servingsEaten?: number;
		/** How much of all of it, 0.5 for half, when nobody says how many it feeds. */
		share?: number;
		deductPantry: boolean;
		day?: string;
		/** How many portions it made, when the owner says so. */
		feeds?: number;
		scale?: number;
		again?: boolean;
	}
) => send('POST', `/v1/cooking/recipes/${segment(id)}/complete`, input, CookReceipt);

/** How much of it was eaten, and of how many, corrected: the diary follows. */
export const correctCook = (
	id: string,
	input: { servingsEaten?: number; feeds?: number; share?: number }
) => send('POST', cookPath(id, '/ate'), input, Cook);

/** What a cook took, and what of that can go back. */
export const readCook = (id: string) => get(cookPath(id), Cook);

/** Out of the diary, and back in the kitchen; 409 once leftovers were eaten or thrown out. */
export const undoCook = (id: string) => send('POST', cookPath(id, '/undo'), undefined, Cook);

export const keepLeftovers = (
	id: string,
	input: { requestId: string; servings: number; location: PantryLocation }
) => send('POST', cookPath(id, '/leftovers'), input, PantryItem);
