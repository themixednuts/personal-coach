import { runLoad } from '#lib/server/effect/sveltekit.js';
import { readGoal } from '#lib/server/goals.js';
import type { LayoutServerLoad } from './$types.js';

export const load: LayoutServerLoad = async (event) => ({
	profile: await runLoad(event, readGoal, {
		unavailable: 'Goals unavailable. Reload to try again.'
	})
});
