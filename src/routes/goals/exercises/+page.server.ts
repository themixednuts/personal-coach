import { Effect } from 'effect';
import type { Target } from '#lib/fitness/targets.js';
import { CoachValidationError, whenAvailable } from '#lib/server/effect/errors.js';
import { readForm } from '#lib/server/effect/form.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { goalInput, readGoal, saveGoal } from '#lib/server/goals.js';
import { today } from '#lib/server/nutrition.js';
import { runPlanAction } from '#lib/server/plan-edit.js';
import { listExercises, readExercise, readPlan, savePlan } from '#lib/server/plan.js';
import type { Actions, PageServerLoad } from './$types.js';

export const load: PageServerLoad = async (event) => {
	const { url } = event;
	const q = (url.searchParams.get('q') ?? '').trim().slice(0, 80);
	const id = url.searchParams.get('exercise');
	const [plan, found, chosen] = await runLoad(
		event,
		Effect.all(
			[
				readPlan,
				q
					? whenAvailable(listExercises(new URLSearchParams({ q, limit: '8' })))
					: Effect.succeed(null),
				id ? whenAvailable(readExercise(id)) : Effect.succeed(null)
			],
			{ concurrency: 'unbounded' }
		),
		{ unavailable: 'Goals unavailable. Reload to try again.' }
	);
	// A name that can't be read falls back to the id.
	const names = await runLoad(
		event,
		Effect.all(
			plan.targets.map((t) => whenAvailable(readExercise(t.exerciseId))),
			{ concurrency: 'unbounded' }
		)
	);
	return {
		today: today(),
		units: plan.units,
		q,
		found: found?.items.map((e) => ({ id: e.id, name: e.name })) ?? null,
		chosen: chosen && {
			id: chosen.id,
			name: chosen.name,
			target: plan.targets.find((t) => t.exerciseId === chosen.id) ?? null,
			bodyweight: chosen.equipment.every((item) =>
				['bodyOnly', 'pullUpBar', 'yogaMat'].includes(item)
			)
		},
		targets: plan.targets.map((target, i) => ({
			...target,
			name: names[i]?.name ?? target.exerciseId
		}))
	};
};

const refuse = (message: string) => new CoachValidationError({ message, fields: {} });

function readMeasure(form: FormData): Target['measure'] | undefined {
	const value = (name: string) => {
		const text = String(form.get(name) ?? '').trim();
		return /^\d{1,4}(\.\d{1,2})?$/.test(text) ? Number(text) : null;
	};
	if (form.get('kind') === 'none') return null;
	if (form.get('kind') === 'seconds') {
		const seconds = value('seconds');
		return seconds === null ? undefined : { kind: 'seconds', seconds };
	}
	if (form.get('kind') === 'load') {
		const [weight, reps] = [value('weight'), value('loadReps')];
		if (weight === null || reps === null) return undefined;
		return { kind: 'load', weight, unit: form.get('unit') === 'kg' ? 'kg' : 'lb', reps };
	}
	const reps = value('reps');
	return reps === null ? undefined : { kind: 'reps', reps };
}

export const actions: Actions = {
	/** Sets one exercise's target. A new one goes last: the first matters most. */
	save: (event) => {
		const program = Effect.gen(function* () {
			const form = yield* readForm(event.request);
			const exerciseId = String(form.get('exerciseId') ?? '');
			const measure = readMeasure(form);
			if (measure === undefined) return yield* refuse('Enter a number, or choose No number.');
			const target: Target = { exerciseId, measure, by: String(form.get('by') ?? '') || null };
			const plan = yield* readPlan;
			const known = plan.targets.some((t) => t.exerciseId === exerciseId);
			yield* savePlan({
				...plan,
				targets: known
					? plan.targets.map((t) => (t.exerciseId === exerciseId ? target : t))
					: [...plan.targets, target]
			});
			// The older free-text "focus lift" is a target now.
			const goal = goalInput(yield* readGoal);
			if (goal.exercise) yield* saveGoal({ ...goal, exercise: '' });
			return { saved: true as const };
		});
		return runPlanAction(event, program, () => '/goals/exercises', true);
	},

	remove: (event) => {
		const program = Effect.gen(function* () {
			const exerciseId = String((yield* readForm(event.request)).get('exerciseId') ?? '');
			const plan = yield* readPlan;
			yield* savePlan({
				...plan,
				targets: plan.targets.filter((t) => t.exerciseId !== exerciseId)
			});
			return { saved: true as const };
		});
		return runPlanAction(event, program, () => '/goals/exercises', true);
	}
};
