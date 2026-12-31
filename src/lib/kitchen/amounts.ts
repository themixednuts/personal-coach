/** How amounts in the kitchen read: "2 cartons", "about 300 g", "some". Unknown is never 0. */
import type { Measured } from '#lib/server/contracts/recipes.js';
import { unitFor } from '#lib/text.js';

type Amount = {
	quantity: number | null;
	unit: string | null;
	approximate?: boolean;
	/** What one of the unit holds. */
	each?: { amount: number; unit: string } | null;
};

const number = new Intl.NumberFormat('en-US', { maximumFractionDigits: 2 });

/** Units that only count the thing itself: "3", not "3 each". */
export const bare = (unit: string | null) => !unit || unit === 'each' || unit === 'whole';

/** Part of a package reads as what is in it: 0.3 heads of garlic are 3 cloves. */
export function amountText({ quantity, unit, approximate, each }: Amount): string {
	if (quantity === null) return 'some';
	if (each && !Number.isInteger(quantity))
		return amountText({ quantity: quantity * each.amount, unit: each.unit, approximate });
	const text = bare(unit)
		? number.format(quantity)
		: `${number.format(quantity)} ${written(quantity, unit!)}`;
	return approximate ? `about ${text}` : text;
}

const fractions = [
	[1 / 8, '⅛'],
	[1 / 4, '¼'],
	[1 / 3, '⅓'],
	[3 / 8, '⅜'],
	[1 / 2, '½'],
	[5 / 8, '⅝'],
	[2 / 3, '⅔'],
	[3 / 4, '¾'],
	[7 / 8, '⅞']
] as const;
/** What measuring cups and spoons come in, beside whole ones. */
const marks = new Map([
	['cup', [0, 1 / 4, 1 / 3, 1 / 2, 2 / 3, 3 / 4, 1]],
	['tbsp', [0, 1 / 2, 1]],
	['tsp', [0, 1 / 8, 1 / 4, 1 / 2, 3 / 4, 1]]
]);
const byWeightOrVolume = new Set(['mg', 'g', 'kg', 'oz', 'lb', 'ml', 'cl', 'dl', 'l', 'fl oz']);

const near = (a: number, b: number) => Math.abs(a - b) < 0.015;

/** The nearest amount there is a cup or spoon for. */
function toMark(n: number, unit: string | null) {
	const parts = marks.get(unit ?? '');
	if (!parts) return n;
	const rest = n % 1;
	return Math.floor(n) + parts.reduce((a, b) => (Math.abs(b - rest) < Math.abs(a - rest) ? b : a));
}

/** A litre is "L": "1 l" reads as eleven. */
const written = (n: number, unit: string) => (unit === 'l' ? 'L' : unitFor(n, unit));

/** What to measure out, as cups and spoons are marked: "1½ tbsp", "⅓ cup", "800 g", "2–3". */
export function measuredText(amount: Measured) {
	const { unit } = amount;
	const quantity = toMark(amount.quantity, unit);
	const quantityMax = amount.quantityMax === null ? null : toMark(amount.quantityMax, unit);
	if (!quantity && amount.quantity)
		return unit === 'tsp' ? 'less than ⅛ tsp' : `${number.format(amount.quantity)} ${unit}`;
	const exact = near(quantity, amount.quantity) && near(quantityMax ?? 0, amount.quantityMax ?? 0);
	const say = (n: number) => {
		if (unit && byWeightOrVolume.has(unit)) return number.format(n >= 10 ? Math.round(n) : n);
		const whole = Math.floor(n + 0.015);
		const rest = n - whole;
		if (rest < 0.015 && whole) return String(whole);
		const part = fractions.find(([value]) => near(value, rest));
		return part ? `${whole || ''}${part[1]}` : number.format(n);
	};
	const most = quantityMax ?? quantity;
	const text = quantityMax === null ? say(quantity) : `${say(quantity)}–${say(quantityMax)}`;
	const about = exact ? '' : 'about ';
	return bare(unit) ? text : `${about}${text} ${written(most <= 1 ? 1 : most, unit!)}`;
}
