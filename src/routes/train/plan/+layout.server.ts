import { runLoad } from '#lib/server/effect/sveltekit.js';
import { readPlan } from '#lib/server/plan.js';
import type { LayoutServerLoad } from './$types.js';

export const load: LayoutServerLoad = async (event) => ({
	plan: await runLoad(event, readPlan, { unavailable: 'Plan unavailable. Reload to try again.' })
});
