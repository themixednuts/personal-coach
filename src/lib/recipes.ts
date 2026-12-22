/**
 * Recipe read models. Suggestions come from `/v1/recipes/suggest`: dishes ranked by pantry
 * coverage, then known cost, calorie fit, cuisine preference and time. Every reason is a fact
 * the server computed; parts that aren't known are absent, never estimated.
 */
export const meals = ['breakfast', 'lunch', 'dinner', 'snack'] as const;
export type Meal = (typeof meals)[number];

// The shapes are the server contracts' decoded types (type-only: nothing server-side ships).
type Contracts = typeof import('#lib/server/contracts/recipes.js');
export type Suggestion = Contracts['Suggestion']['Type'];
export type SuggestPage = Contracts['SuggestPage']['Type'];
/** One dish in search results, with its variations. */
export type Dish = Contracts['Dish']['Type'];
export type RecipeDetail = Contracts['RecipeDetail']['Type'];

/** "middleEastern" or "middle-eastern" → "Middle Eastern". */
export const cuisineLabel = (slug: string) =>
	slug
		.replace(/([a-z])([A-Z])/g, '$1 $2')
		.replace(/[-_]+/g, ' ')
		.replace(/\b\w/g, (c) => c.toUpperCase());

/** "45 min · serves 4 · Dominican": only the facts the recipe states. */
export function recipeFacts(r: {
	totalMinutes: number | null;
	servings: number | null;
	cuisine: string | null;
	area?: string | null;
}) {
	const facts: string[] = [];
	if (r.cuisine) facts.push(cuisineLabel(r.cuisine));
	else if (r.area) facts.push(r.area);
	if (r.totalMinutes) facts.push(`${r.totalMinutes} min`);
	if (r.servings) facts.push(`serves ${r.servings}`);
	return facts;
}

/** A variation's name for a switcher: its label, else its source. */
export const variationName = (v: {
	variationLabel: string | null;
	sourceName: string | null;
	name: string;
}) => v.variationLabel ?? v.sourceName ?? v.name;

export type Nutrition = Contracts['Nutrition']['Type'];
type MacroFit = NonNullable<Suggestion['breakdown']['macroFit']>;

const whole = (n: number) => new Intl.NumberFormat('en-US', { maximumFractionDigits: 0 }).format(n);

/** "Fits · 480 kcal, 32 g protein per serving" from `breakdown.macroFit`; null when unknown. */
export function macroFitText(m: MacroFit | null) {
	if (!m || m.kcal === null) return null;
	const parts = [
		`${whole(m.kcal)} kcal`,
		m.proteinG !== null ? `${whole(m.proteinG)} g protein` : null
	].filter(Boolean);
	const fit = m.fit === 'fits' ? 'Fits what’s left' : m.fit === 'over' ? 'Over what’s left' : null;
	return [fit, `${parts.join(', ')} per serving`].filter(Boolean).join(' · ');
}

/** "$3.20 to buy" / "$3.20 to buy + 1 unpriced", as the server words it; null with no price known. */
export function costText(b: Suggestion['breakdown']) {
	const money = (cents: number) => `$${(cents / 100).toFixed(2)}`;
	if (!b.missing.length) return null;
	if (b.costCents !== null && !b.unpricedCount) return `${money(b.costCents)} to buy`;
	if (b.pricedCents) return `${money(b.pricedCents)} to buy + ${b.unpricedCount} unpriced`;
	return null;
}

/** Why a recipe's nutrition isn't known, in one line (never a zero). */
export function nutritionGap(n: Nutrition) {
	if (n.perServing?.kcal != null) return null;
	if (
		n.servings === null &&
		(n.computed?.wholeRecipe.kcal != null || n.basis === 'page' || n.basis === 'myPlate')
	)
		return 'Servings not set, so a serving’s nutrition is unknown.';
	const missing = n.computed?.missing.length ?? 0;
	if (missing)
		return `${missing} ${missing === 1 ? 'ingredient isn’t' : 'ingredients aren’t'} counted yet, so nutrition is unknown.`;
	return 'No nutrition is recorded for this recipe.';
}
