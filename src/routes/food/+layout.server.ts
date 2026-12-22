import { whenAvailable } from '#lib/server/effect/errors.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { listPantry } from '#lib/server/pantry.js';
import type { LayoutServerLoad } from './$types.js';

const roots = ['/food', '/food/cook', '/food/pantry'];

/** The Pantry sub-tab's item count (only on the three Food tabs, where the sub-tabs show). */
export const load: LayoutServerLoad = async (event) => {
	event.depends('coach:kitchen');
	if (!roots.includes(event.url.pathname)) return { subCounts: null };
	const pantry = await runLoad(event, whenAvailable(listPantry));
	return { subCounts: pantry ? { '/food/pantry': pantry.length } : null };
};
