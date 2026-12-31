import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { readWeights } from '#lib/server/body.js';
import { readIntake, today } from '#lib/server/nutrition.js';
import { readExercise, readPlan } from '#lib/server/plan.js';
import type { PageServerLoad } from './$types.js';

export const load: PageServerLoad = async (event) => {
	const [plan, weights, intake] = await runLoad(
		event,
		Effect.all(
			[whenAvailable(readPlan), whenAvailable(readWeights(1)), whenAvailable(readIntake)],
			{
				concurrency: 'unbounded'
			}
		)
	);
	const names = await runLoad(
		event,
		Effect.all(
			(plan?.targets ?? []).map((t) => whenAvailable(readExercise(t.exerciseId))),
			{ concurrency: 'unbounded' }
		)
	);
	return {
		today: today(),
		weightNow: weights?.entries[0]?.weightLb ?? null,
		/** Creatine's water is in that weight. */
		water: weights?.water ?? null,
		/** Worked out from the owner's data, where they set no target. */
		eating: intake?.targets ?? null,
		/** Null when the plan didn't answer: unknown, not unset. */
		trainingGoal: plan?.goal ?? null,
		targets: (plan?.targets ?? []).map((target, i) => ({
			...target,
			name: names[i]?.name ?? target.exerciseId
		}))
	};
};
