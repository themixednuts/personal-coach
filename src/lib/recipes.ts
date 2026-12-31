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
	const about = m.basis === 'estimated' || m.basis === 'page' ? 'about ' : '';
	const parts = [
		`${about}${whole(m.kcal)} kcal`,
		m.proteinG !== null ? `${about}${whole(m.proteinG)} g protein` : null
	].filter(Boolean);
	const fit = m.fit === 'fits' ? 'Fits what’s left' : m.fit === 'over' ? 'Over what’s left' : null;
	return [fit, `${parts.join(', ')} per serving`].filter(Boolean).join(' · ');
}

/** The answers to "How much of it did you eat?", as they are kept. */
export const shares = [
	[1, 'All'],
	[0.5, 'Half'],
	[0.333, 'A third'],
	[0.25, 'A quarter']
] as const;

/** "Half", "40%". */
export const shareText = (share: number) =>
	shares.find(([known]) => Math.abs(known - share) < 0.001)?.[1] ?? `${whole(share * 100)}%`;

/** "About 1,900 kcal and 120 g protein in the whole dish"; null when neither is known. */
export function wholeDishText(
	dish: { kcal: number | null; proteinG: number | null } | null,
	what = 'the whole dish'
) {
	if (!dish) return null;
	const known = [
		dish.kcal === null ? null : `${whole(dish.kcal)} kcal`,
		dish.proteinG === null ? null : `${whole(dish.proteinG)} g protein`
	].filter(Boolean);
	return known.length ? `About ${known.join(' and ')} in ${what}` : null;
}

/**
 * What one cook puts in the diary for the servings eaten, said before it is saved. An estimate is
 * "about". Null when nobody knows what a serving is.
 */
export function cookedPortion(
	recipe: {
		nutrition: Nutrition;
		estimate: { kcal: number | null; proteinG: number | null; portions: number | null } | null;
	},
	eaten: string
) {
	const { estimate } = recipe;
	const one = (value: number | null) => (value === null ? null : value / estimate!.portions!);
	const stated = recipe.nutrition.perServing;
	const per =
		stated?.kcal != null || stated?.proteinG != null
			? stated
			: estimate?.portions
				? { kcal: one(estimate.kcal), proteinG: one(estimate.proteinG) }
				: null;
	if (!per) return null;
	const about = per !== stated || recipe.nutrition.basis === 'page';
	const servings = Number(eaten.trim().replace(',', '.')) || 1;
	const word = about ? 'about ' : '';
	const numbers = [
		per.kcal === null ? 'calories not known' : `${word}${whole(per.kcal * servings)} kcal`,
		per.proteinG === null
			? 'protein not known'
			: `${word}${whole(per.proteinG * servings)} g protein`
	];
	const of = `${servings} ${servings === 1 ? 'serving' : 'servings'}: ${numbers.join(', ')}.`;
	return {
		about,
		text: `${of} ${per === stated ? `${recipe.nutrition.label ?? ''}.` : 'An estimate, worked out from the ingredients.'}`
	};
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
