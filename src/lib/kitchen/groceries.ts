/** How groceries read: where they are in the store, what is sold, and what it was last time. */
import type { Dinners, Purchase, aisles } from '#lib/server/contracts/food.js';
import { monthDay } from '#lib/dates.js';
import { amountText } from './amounts.js';

export type Aisle = (typeof aisles)[number];

/** In the order most stores are walked. */
export const aisleLabels: [Aisle, string][] = [
	['produce', 'Produce'],
	['bakery', 'Bakery'],
	['shelves', 'Shelves'],
	['spices', 'Spices & oils'],
	['drinks', 'Drinks'],
	['household', 'Household'],
	['meat', 'Meat & fish'],
	['dairy', 'Dairy & eggs'],
	['frozen', 'Frozen'],
	['other', 'Other']
];

/** The aisles that have something, each with its lines in the order they came. */
export const byAisle = <T extends { aisle: Aisle }>(lines: readonly T[]) =>
	aisleLabels
		.map(([aisle, label]) => ({ aisle, label, lines: lines.filter((l) => l.aisle === aisle) }))
		.filter((group) => group.lines.length > 0);

/** What a cook measures out. Nobody buys a tablespoon of oil. */
const measures = new Set([
	'tsp',
	'tbsp',
	'cup',
	'clove',
	'pinch',
	'dash',
	'sprig',
	'slice',
	'leaf'
]);
const kilos: Record<string, string> = { g: 'kg', ml: 'l' };
const weighed = new Set(['mg', 'g', 'kg', 'oz', 'lb', 'ml', 'cl', 'dl', 'l', 'fl oz']);

/**
 * How much to buy, to go beside the name: "4.5 kg", and 1 pepper where half of one is needed.
 * Null for what a cook measures out.
 */
export function buyText({ quantity, unit }: { quantity: number | null; unit: string | null }) {
	if (quantity === null || measures.has(unit ?? '')) return null;
	if (!weighed.has(unit ?? '')) return amountText({ quantity: Math.ceil(quantity), unit });
	const kilo = kilos[unit ?? ''];
	return kilo && quantity >= 1000
		? amountText({ quantity: quantity / 1000, unit: kilo })
		: amountText({ quantity, unit });
}

/** "needs 1 tbsp", where that says nothing about what to buy. */
export const needsText = ({ quantity, unit }: { quantity: number | null; unit: string | null }) =>
	quantity !== null && measures.has(unit ?? '') ? `needs ${amountText({ quantity, unit })}` : null;

export const dollars = (cents: number) =>
	(cents / 100).toLocaleString('en-US', { style: 'currency', currency: 'USD' });

/** "2 × 3 lb · $17.94, paid Dec 1". No price is no word about it. */
export function purchaseText(purchase: Purchase) {
	const size = amountText({ ...purchase.package });
	const packs = purchase.packages === 1 ? size : `${purchase.packages} × ${size}`;
	return purchase.cents === null || !purchase.paidOn
		? `Buy ${packs}`
		: `Buy ${packs} · ${dollars(purchase.cents)}, paid ${monthDay(purchase.paidOn)}`;
}

/** What the list costs, as far as anyone knows, and whether the groceries money covers that. */
export function costLines({ cost, budgetLeftCents }: Pick<Dinners, 'cost' | 'budgetLeftCents'>) {
	const all = cost.priced + cost.unpriced;
	if (!all) return [];
	if (cost.knownCents === null || !cost.oldest)
		return ['Prices are unknown until you add what you paid.'];
	const lines = [
		cost.unpriced
			? `${dollars(cost.knownCents)} for ${cost.priced} of ${all}. The other ${cost.unpriced} have no price yet.`
			: `${dollars(cost.knownCents)} at the last prices you paid.`
	];
	if (budgetLeftCents !== null) {
		const left = `${dollars(Math.max(0, budgetLeftCents))} left for groceries this month`;
		if (cost.knownCents > budgetLeftCents) lines.push(`More than the ${left}.`);
		else lines.push(cost.unpriced ? `${left}, before the unpriced ones.` : `Fits: ${left}.`);
	}
	return lines;
}
