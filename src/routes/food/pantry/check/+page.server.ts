import { Effect } from 'effect';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { placeOf } from '#lib/server/kitchen-forms.js';
import { today } from '#lib/server/nutrition.js';
import { listPantry, pantryLocations } from '#lib/server/pantry.js';
import type { PageServerLoad } from './$types.js';

/** Going past a shelf and saying what is still there. What was longest unseen comes first. */
export const load: PageServerLoad = async (event) => {
	event.depends('coach:kitchen');
	const items = await runLoad(
		event,
		Effect.map(listPantry, (all) =>
			all.toSorted(
				(a, b) => Date.parse(a.seenAt) - Date.parse(b.seenAt) || a.name.localeCompare(b.name)
			)
		)
	);
	const place =
		placeOf(event.url.searchParams.get('place')) ??
		pantryLocations.find((p) => items.some((item) => item.location === p && item.quantity !== 0)) ??
		'fridge';
	return { today: today(), requestId: crypto.randomUUID(), place, items };
};
