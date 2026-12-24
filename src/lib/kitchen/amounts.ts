/** How amounts in the kitchen read: "2 cartons", "about 300 g", "some". Unknown is never 0. */
import { unitFor } from '#lib/text.js';

type Amount = { quantity: number | null; unit: string | null; approximate?: boolean };

const number = new Intl.NumberFormat('en-US', { maximumFractionDigits: 2 });

/** Units that only count the thing itself: "3", not "3 each". */
export const bare = (unit: string | null) => !unit || unit === 'each' || unit === 'whole';

export function amountText({ quantity, unit, approximate }: Amount) {
	if (quantity === null) return 'some';
	const text = bare(unit)
		? number.format(quantity)
		: `${number.format(quantity)} ${unitFor(quantity, unit!)}`;
	return approximate ? `about ${text}` : text;
}
