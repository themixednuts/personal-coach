import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { readExercise, readPlan, savePlan, setHistory } from '#lib/server/plan.js';
import type { Actions, PageServerLoad } from './$types.js';

export const load: PageServerLoad = async (event) => {
	const { params } = event;
	const [exercise, plan, history] = await runLoad(
		event,
		Effect.all(
			[readExercise(params.id), whenAvailable(readPlan), whenAvailable(setHistory(params.id))],
			{
				concurrency: 'unbounded'
			}
		),
		{ notFound: 'Exercise not found.' }
	);
	return {
		exercise,
		pref: plan?.exercisePrefs[exercise.id] ?? null,
		planVersion: plan?.version ?? null,
		units: plan?.units ?? 'lb',
		history: (history ?? []).slice(0, 10)
	};
};

export const actions: Actions = {
	/** Prefer, exclude or clear this exercise in My plan. */
	pref: async (event) => {
		const { params } = event;
		const value = String((await event.request.formData()).get('pref'));
		const program = Effect.gen(function* () {
			const plan = yield* readPlan;
			const prefs = { ...plan.exercisePrefs };
			if (value === 'prefer' || value === 'exclude') prefs[params.id] = value;
			else delete prefs[params.id];
			yield* savePlan({ ...plan, exercisePrefs: prefs });
			return { pref: prefs[params.id] ?? null };
		});
		return runAction(event, program, {
			redirectTo: () => `/train/exercises/${params.id}`,
			failure: (problem) => ({
				message:
					problem.status === 409 || problem.status === 422
						? problem.message
						: "Couldn't save. Try again."
			})
		});
	}
};
