import { runLoad } from '#lib/server/effect/sveltekit.js';
import { planBasis } from '#lib/server/plan.js';
import type { PageServerLoad } from './$types.js';

/** Train · What the plan looks at. */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	return runLoad(event, planBasis, { unavailable: "This didn't load. Reload to try again." });
};
