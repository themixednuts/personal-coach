import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { runPlanAction } from '#lib/server/plan-edit.js';
import { readExercise, readPlan, savePlan } from '#lib/server/plan.js';
import type { Actions, PageServerLoad } from './$types.js';

export const load: PageServerLoad = async (event) => {
	const { plan } = await event.parent();
	const entries = Object.entries(plan.exercisePrefs);
	// A name that can't be read falls back to the id.
	const exercises = await runLoad(
		event,
		Effect.all(
			entries.map(([id]) => whenAvailable(readExercise(id))),
			{ concurrency: 'unbounded' }
		)
	);
	const rows = entries
		.map(([id, pref], i) => ({ id, pref, name: exercises[i]?.name ?? id }))
		.sort((a, b) => a.name.localeCompare(b.name));
	return { rows };
};

export const actions: Actions = {
	/** Clears one exercise's preference. */
	clear: async (event) => {
		const id = String((await event.request.formData()).get('id') ?? '');
		const program = Effect.gen(function* () {
			const plan = yield* readPlan;
			const prefs = { ...plan.exercisePrefs };
			delete prefs[id];
			yield* savePlan({ ...plan, exercisePrefs: prefs });
			return { cleared: id };
		});
		return runPlanAction(event, program, () => '/train/plan/exercises');
	}
};
