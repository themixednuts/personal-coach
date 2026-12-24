import { monthDay, noon } from '#lib/dates.js';
import type { PantryEvent } from '#lib/server/pantry.js';
import { amountText } from './amounts.js';

/** A line of a batch's history as the owner reads it. */

type Line = Pick<
	PantryEvent,
	'kind' | 'amount' | 'amountUnit' | 'unit' | 'after' | 'approximate' | 'details' | 'cook'
>;

function change({ field, from, to }: PantryEvent['details'][number]) {
	const day = (value: string) => monthDay(noon(value));
	if (field === 'location') return `moved to the ${to}`;
	if (field === 'openedOn') return to ? `opened ${day(to)}` : 'not open after all';
	if (field === 'expiresOn') return to ? `use by ${day(to)}` : 'date cleared';
	if (field === 'name') return `renamed from “${from}”`;
	return to ? `one holds ${to}` : 'what one holds cleared';
}

export function eventText(line: Line) {
	const { kind, amount, amountUnit, unit, after, approximate, cook } = line;
	const asked = amount === null ? null : amountText({ quantity: amount, unit: amountUnit ?? unit });
	switch (kind) {
		case 'added':
			return after === null
				? 'Added, amount not known'
				: `Added ${amountText({ quantity: after, unit })}`;
		case 'used':
			return asked ? `Used ${asked}` : 'All gone';
		case 'cooked': {
			const what = cook ? `Cooked ${cook.recipeName}` : 'Cooked';
			return asked ? `${what}: took ${approximate ? 'about ' : ''}${asked}` : what;
		}
		case 'threwOut':
			return asked ? `Threw out ${asked}` : 'Threw it out';
		case 'counted':
			return [
				after === 0
					? 'Counted: none left'
					: `Counted: ${amountText({ quantity: after, unit, approximate })}`,
				...line.details.map(change)
			].join(', ');
		case 'checked':
			return 'Still there';
		case 'removed':
			return 'Taken off the shelf';
		case 'restored':
			return 'Back on the shelf';
		case 'undone':
			return 'Undid a change';
		default: {
			const text = line.details.map(change).join(', ');
			return text ? text.charAt(0).toUpperCase() + text.slice(1) : 'Edited';
		}
	}
}

/** What was left after it, where that isn't in the line already. */
export const leftText = ({ kind, after, unit }: Line) =>
	after === null || !['used', 'cooked', 'threwOut', 'undone'].includes(kind)
		? null
		: after === 0
			? 'none left'
			: `${amountText({ quantity: after, unit })} left`;
