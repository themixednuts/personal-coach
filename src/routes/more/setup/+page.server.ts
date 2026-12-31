import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { readReceived } from '#lib/server/health.js';
import { readGoal } from '#lib/server/goals.js';
import { moneyStatus } from '#lib/server/money/api.js';
import { readPlan } from '#lib/server/plan.js';
import { readSetup } from '#lib/server/setup.js';
import { readSleep } from '#lib/server/sleep.js';
import { readSupplements } from '#lib/server/supplements.js';
import type { PageServerLoad } from './$types.js';

export const load: PageServerLoad = async (event) => {
	const [plan, profile, setup] = await runLoad(
		event,
		Effect.all([readPlan, readGoal, readSetup], { concurrency: 'unbounded' }),
		{ unavailable: 'Your setup is unavailable. Reload to try again.' }
	);
	// Null is "didn't answer", which isn't the same as not connected.
	const [money, health, sleep, taking] = await runLoad(
		event,
		Effect.all(
			[
				whenAvailable(moneyStatus(false)),
				whenAvailable(readReceived),
				whenAvailable(readSleep),
				whenAvailable(readSupplements)
			],
			{
				concurrency: 'unbounded'
			}
		)
	);
	return {
		plan,
		goal: profile.goal,
		questions: setup.questions,
		sleep,
		supplements: taking?.items.map((item) => item.name) ?? [],
		budget: money && money.status === 'connected',
		// Whichever app sends it: connected is that something arrived.
		health: health && (health.received.length > 0 || health.test !== null)
	};
};
