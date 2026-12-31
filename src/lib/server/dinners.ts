import { Effect } from 'effect';
import { Dinners, ListMade, RefusedDishes } from './contracts/food.js';
import { exec, get, segment, send } from './effect/http.js';
import { proxied } from './recipes.js';

/** The next seven days, what they need, and what that costs as far as known. */
export const readDinners = (minutes: number | null) =>
	get(`/v1/dinners${minutes ? `?minutes=${minutes}` : ''}`, Dinners).pipe(
		Effect.map((week) => ({
			...week,
			days: week.days.map((day) => ({ ...day, dish: day.dish && proxied(day.dish) })),
			big: week.big.map((one) => ({ ...one, dish: proxied(one.dish) }))
		}))
	);

const dayPath = (day: string, suffix = '') => `/v1/dinners/${segment(day)}${suffix}`;

export const chooseDinner = (
	day: string,
	dinner: { kind: 'cook' | 'leftovers'; recipeId: string } | { kind: 'out' }
) => exec('PUT', dayPath(day), dinner);

/** Back to a suggestion, also to a dish that was swapped away. */
export const unchooseDinner = (day: string) => exec('DELETE', dayPath(day));

/** Something else than this recipe that day. */
export const swapDinner = (day: string, recipeId: string) =>
	exec('POST', dayPath(day, '/swap'), { recipeId });

/** Settles the dinners and puts these foods on the shopping list. Twice adds nothing. */
export const listForDinners = (foods: readonly string[], minutes: number | null) =>
	send('POST', '/v1/dinners/list', { foods, ...(minutes ? { minutes } : {}) }, ListMade);

/** Dishes never to suggest. */
export const readRefused = get('/v1/dinners/refused', RefusedDishes);
export const refuseDish = (dishId: string) => exec('PUT', `/v1/dinners/refused/${segment(dishId)}`);
export const allowDish = (dishId: string) =>
	exec('DELETE', `/v1/dinners/refused/${segment(dishId)}`);
