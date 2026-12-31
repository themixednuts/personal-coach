import { Effect } from 'effect';
import { EatNow } from './contracts/food.js';
import { get } from './effect/http.js';
import { proxied } from './recipes.js';

/** What the owner can eat right now, the best fit first (`/v1/eat-now`). */
export const readEatNow = get('/v1/eat-now', EatNow).pipe(
	Effect.map((now) => ({ ...now, offers: now.offers.map(proxied) }))
);
