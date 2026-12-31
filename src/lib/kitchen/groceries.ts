/** How groceries read: where they are in the store, what is sold, and what it was last time. */
import type { Dinners, PlannedDish, Purchase, aisles } from '#lib/server/contracts/food.js';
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
const grams: Record<string, number> = {
	mg: 0.001,
	g: 1,
	kg: 1000,
	oz: 28.349523125,
	lb: 453.59237
};
const millilitres: Record<string, number> = {
	ml: 1,
	cl: 10,
	dl: 100,
	l: 1000,
	'fl oz': 29.5735295625
};
const weighed = (unit: string | null) => unit !== null && (unit in grams || unit in millilitres);

type Some = { quantity: number | null; unit: string | null };
type Measured = { quantity: number; unit: string | null };

/** Exact, or null between units that don't meet. */
function inUnit({ quantity, unit }: Measured, to: string | null) {
	if (unit === to) return quantity;
	for (const kind of [grams, millilitres])
		if (unit! in kind && to! in kind) return (quantity * kind[unit!]) / kind[to!];
	return null;
}

/** A weight or volume as a US label or scale says it: 380 g is 13.4 oz, 900 g is 2 lb. */
export function usAmount({ quantity, unit }: Measured): Measured {
	if (unit !== null && unit in grams) {
		const ounces = inUnit({ quantity, unit }, 'oz')!;
		return ounces < 16 ? { quantity: ounces, unit: 'oz' } : { quantity: ounces / 16, unit: 'lb' };
	}
	return unit !== null && unit in millilitres
		? { quantity: inUnit({ quantity, unit }, 'fl oz')!, unit: 'fl oz' }
		: { quantity, unit };
}

/** To a tenth. */
const tenth = (n: number) => Math.round(n * 10) / 10;
/** Up to the next one, but not for a hair over: 2.0004 is 2. */
const up = (n: number, step: number) => Math.ceil(n / step - 0.02) * step;

/** "Chicken thighs 8", not "8 thighs". */
const saidByName = (name: string | undefined, unit: string | null) =>
	!!name && !!unit && new RegExp(`\\b${unit}s?\\b`, 'i').test(name);

/**
 * How much to buy where no package is known, to go beside the name: "14 oz", and 1 pepper where
 * half of one is needed. Null for what a cook measures out. What the owner typed (`asTyped`) stays
 * in their own words.
 */
export function buyText({ quantity, unit, name }: Some & { name?: string }, asTyped = false) {
	if (quantity === null || measures.has(unit ?? '')) return null;
	if (weighed(unit)) {
		if (asTyped) return amountText({ quantity, unit });
		const amount = usAmount({ quantity, unit });
		return amountText({
			...amount,
			quantity: tenth(up(amount.quantity, amount.unit === 'lb' ? 0.1 : 1))
		});
	}
	return amountText({ quantity: Math.ceil(quantity), unit: saidByName(name, unit) ? null : unit });
}

/** What one picks up: "1 can", "2 cartons", "3 lb", "2 × 3 lb". */
export function packText({ packages, package: { quantity, unit } }: Purchase) {
	if (!weighed(unit)) return amountText({ quantity: quantity * packages, unit });
	const size = amountText({ quantity, unit });
	return packages === 1 ? size : `${packages} × ${size}`;
}

/**
 * The amount the recipes need, small beside what one picks up: "needs 8.5 of about 8.9 oz", "needs
 * 7 of about 10 cloves", "needs 28.3 oz, 15 oz each". Without a package only what a cook measures
 * out: "needs 1 tbsp".
 */
export function needsText({ quantity, unit }: Some, purchase: Purchase | null = null) {
	if (quantity === null) return null;
	if (!purchase) return measures.has(unit ?? '') ? `needs ${amountText({ quantity, unit })}` : null;
	const { packages, holds, approximate } = purchase;
	const inside = holds ?? purchase.package;
	const needed = inUnit({ quantity, unit }, inside.unit);
	const about = approximate ? 'about ' : '';
	if (needed === null) {
		const same = unit === purchase.package.unit;
		return same ? null : `needs ${amountText({ ...usAmount({ quantity, unit }) })}`;
	}
	const one = weighed(inside.unit) ? tenth(needed) : needed;
	return packages === 1
		? `needs ${amountText({ quantity: one, unit: null })} of ${about}${amountText({ ...inside })}`
		: `needs ${amountText({ quantity: one, unit: inside.unit })}${holds ? `, ${about}${amountText({ ...inside })} each` : ''}`;
}

/** What a line says in the store: what to pick up, and what it is for. */
export function shopText(
	line: Some & { name: string; purchase: Purchase | null; reason?: string }
) {
	const pick = line.purchase ? packText(line.purchase) : buyText(line, line.reason === 'manual');
	const needs = needsText(line, line.purchase);
	return { pick, needs, paid: line.purchase && paidText(line.purchase) };
}

/** The recipe's own word beside the store's: "aubergine" in the recipe. */
export const saidText = (said: string) => `"${said}" in the recipe`;

/** "Half the recipe, 2 portions", "8 portions, 4 to freeze". Null when there is nothing to say. */
export function madeText({ part, portions, freeze }: NonNullable<PlannedDish['made']>) {
	const much =
		part === null
			? null
			: part === 'half'
				? 'half the recipe'
				: part === 'double'
					? 'double the recipe'
					: part === 'three times'
						? 'three times the recipe'
						: `${part} of the recipe`;
	const many = portions && `${portions} ${portions === 1 ? 'portion' : 'portions'}`;
	const text = [much, many, freeze ? `${freeze} to freeze` : null].filter(Boolean).join(', ');
	return text ? text[0].toUpperCase() + text.slice(1) : null;
}

/** "2.2 lb beef and 14 oz potatoes". */
export const takesText = (takes: readonly { name: string; amount: Measured }[]) =>
	takes
		.map(({ name, amount }) => {
			const us = usAmount(amount);
			return `${amountText({ ...us, quantity: tenth(us.quantity) })} ${name}`;
		})
		.join(' and ');

/** Who says what a package holds, for those the owner never bought. */
export const sizesNote = (lines: readonly { purchase: Purchase | null }[]) => {
	const sources = lines.flatMap(({ purchase }) => purchase?.source ?? []);
	if (!sources.length) return null;
	const names = new Set(sources.map((source) => (source.startsWith('USDA') ? 'USDA' : source)));
	return `Package sizes are what US stores usually sell (${[...names].sort().reverse().join(', ')}). What you bought before counts first.`;
};

export const dollars = (cents: number) =>
	(cents / 100).toLocaleString('en-US', { style: 'currency', currency: 'USD' });

/** "$17.94, paid Dec 1". No price is no word about it. */
export const paidText = ({ cents, paidOn }: Purchase) =>
	cents === null || !paidOn ? null : `${dollars(cents)}, paid ${monthDay(paidOn)}`;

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
