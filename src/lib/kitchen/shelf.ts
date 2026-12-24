import { monthDay, noon, plusDays } from '#lib/dates.js';
import type { PantryItem } from '#lib/server/pantry.js';
import { amountText } from './amounts.js';

/** How the kitchen's batches read on a shelf: one food each, soonest first. */

export const places = [
	{ id: 'fridge', label: 'Fridge' },
	{ id: 'freezer', label: 'Freezer' },
	{ id: 'pantry', label: 'Pantry' }
] as const;
export const placeLabel = (id: PantryItem['location']) =>
	places.find((place) => place.id === id)!.label;

/** Leftovers without a date of their own: how long the USDA says they keep in the fridge. */
export const leftoverDays = {
	from: 3,
	to: 4,
	source: 'USDA',
	href: 'https://www.fsis.usda.gov/food-safety/safe-food-handling-and-preparation/food-safety-basics/leftovers-and-food-safety'
} as const;

export type Due = {
	text: string;
	/** Within 3 days, or past. */
	soon: boolean;
	/** Worked out from the source's rule, not a date anyone entered. */
	estimated: boolean;
};

const daysBetween = (from: string, to: string) =>
	Math.round((Date.parse(`${to}T00:00:00Z`) - Date.parse(`${from}T00:00:00Z`)) / 86_400_000);

/** When it should be used, on the owner's own dates; leftovers without one on the USDA's rule. */
export function due(item: PantryItem, today: string): Due | null {
	if (item.expiresOn) {
		const days = daysBetween(today, item.expiresOn);
		const text =
			days < 0
				? `past its date, ${monthDay(noon(item.expiresOn))}`
				: days === 0
					? 'use today'
					: days === 1
						? 'use by tomorrow'
						: `use by ${monthDay(noon(item.expiresOn))}`;
		return { text, soon: days <= 3, estimated: false };
	}
	if (item.cookId === null || item.location !== 'fridge') return null;
	const age = daysBetween(localDay(item.addedAt), today);
	return {
		text:
			age > leftoverDays.to
				? `cooked ${age} days ago; ${leftoverDays.source}: ${leftoverDays.from} to ${leftoverDays.to}`
				: `about ${monthDay(noon(plusDays(localDay(item.addedAt), leftoverDays.to)))} at the latest (${leftoverDays.source})`,
		soon: true,
		estimated: true
	};
}

/** The day it is where the owner is, of a moment in UTC. */
function localDay(at: string) {
	const date = new Date(at);
	const two = (n: number) => String(n).padStart(2, '0');
	return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
}

const measures = new Set('g kg mg ml l oz lb cup tbsp tsp'.split(' ').concat('fl oz'));
/** Counted one by one, rather than measured. */
export const isCounted = ({ quantity, unit }: PantryItem) =>
	quantity !== null && Number.isInteger(quantity) && !measures.has(unit);

export const isGone = (item: PantryItem) => item.quantity === 0;

export type Food = {
	/** Batches of one food share it; a cook's leftovers are a food of their own. */
	key: string;
	name: string;
	/** In the order they get used: open ones, then soonest date, undated, oldest. */
	batches: PantryItem[];
};

const foodOf = (item: PantryItem) =>
	item.cookId ? `cook:${item.cookId}` : (item.foodKey ?? `item:${item.id}`);

function inOrder(a: PantryItem, b: PantryItem) {
	const rank = (item: PantryItem) =>
		[item.openedOn ? 0 : 1, item.expiresOn ?? '9999', item.addedAt] as const;
	const [x, y] = [rank(a), rank(b)];
	return Number(x[0]) - Number(y[0]) || x[1].localeCompare(y[1]) || x[2].localeCompare(y[2]);
}

/** What there is, by food. Nothing that ran out. */
export function foods(items: readonly PantryItem[]): Food[] {
	const byKey = new Map<string, PantryItem[]>();
	for (const item of items) {
		if (isGone(item)) continue;
		const key = foodOf(item);
		byKey.set(key, [...(byKey.get(key) ?? []), item]);
	}
	return [...byKey].map(([key, batches]) => {
		batches.sort(inOrder);
		return { key, name: batches[0].name, batches };
	});
}

/** The other batches of an item's food, and itself. */
export const sameFood = (items: readonly PantryItem[], item: PantryItem) =>
	items.filter((other) => foodOf(other) === foodOf(item)).sort(inOrder);

/** "3 cans", "2 cans + 400 g", "3 cans + some": added up only within one unit. */
export function totalText(batches: readonly PantryItem[]) {
	const sums = new Map<string, { quantity: number; unit: string; approximate: boolean }>();
	let some = false;
	for (const { quantity, unit, approximate } of batches) {
		if (quantity === null) {
			some = true;
			continue;
		}
		const sum = sums.get(unit) ?? { quantity: 0, unit, approximate: false };
		sums.set(unit, {
			quantity: Math.round((sum.quantity + quantity) * 1000) / 1000,
			unit,
			approximate: sum.approximate || approximate
		});
	}
	const parts = [...sums.values()].map(amountText);
	return [...parts, ...(some ? ['some'] : [])].join(' + ');
}

/** The first of a food's batches to say when, on the shelf it stands on. */
export const soonest = (batches: readonly PantryItem[], today: string) =>
	batches.map((batch) => due(batch, today)).find((d) => d?.soon) ??
	batches.map((batch) => due(batch, today)).find((d) => d !== null) ??
	null;
