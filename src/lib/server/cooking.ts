import { CookReceipt, CookRecipe } from './contracts/recipes.js';
import { get, segment, send } from './effect/http.js';

export type { CookReceipt, CookRecipe } from './contracts/recipes.js';

/** Cook mode's read model for any library recipe. An unknown recipe or step is a 404. */
export const readCookRecipe = (id: string, step: string) =>
	get(`/v1/cooking/recipes/${segment(id)}?step=${step}`, CookRecipe);

/** "I cooked this": logs food when the nutrition is known and takes the ingredients out of the pantry. */
export const completeCook = (
	id: string,
	input: { requestId: string; servingsEaten: number; deductPantry: boolean }
) => send('POST', `/v1/cooking/recipes/${segment(id)}/complete`, input, CookReceipt);
