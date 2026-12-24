/** What a recipe's ingredients need, next to what the kitchen has. */
import type { CookRecipe } from '#lib/server/contracts/recipes.js';
import { measuredText } from './amounts.js';

type Need = CookRecipe['ingredients'][number];

const notCounted = {
	optional: 'Optional',
	garnish: 'Garnish',
	staple: 'Staple',
	toTaste: 'To taste'
} as const;

/** What there is to say about a line, or null when it is simply there. */
export function pantryNote({ pantry }: Need) {
	const { status, notCountedReason, short, shortUnit } = pantry;
	if (status === 'have') return null;
	if (status === 'amountUnknown') return 'On hand · amount unknown';
	if (status === 'notCounted')
		return `${notCountedReason ? notCounted[notCountedReason] : 'Not counted'} · not counted`;
	// With nothing there, all of it is missing.
	if (status === 'none' || short === null) return status === 'none' ? 'Missing' : 'Short';
	return `Short · buy ${measuredText({ quantity: short, quantityMax: null, unit: shortUnit })}`;
}

export const toBuy = (recipe: CookRecipe) =>
	recipe.ingredients.filter((i) => i.pantry.status === 'none' || i.pantry.status === 'short');
