import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { unknownSizes } from '#lib/fitness/gear.js';
import {
	forgetRemovedPlace,
	pick,
	readRemovedPlace,
	runPlanAction
} from '#lib/server/plan-edit.js';
import { locationPreset, readPlan, savePlan } from '#lib/server/plan.js';
import type { Actions, PageServerLoad } from './$types.js';

export const load: PageServerLoad = ({ cookies, url }) => {
	const removed = readRemovedPlace(cookies);
	const id = url.searchParams.get('removed');
	return {
		removed: removed && removed.location.id === id ? { name: removed.location.name } : null
	};
};

export const actions: Actions = {
	/** Puts the last removed place back where it was, default flag included. */
	undo: (event) => {
		const { cookies } = event;
		const removed = readRemovedPlace(cookies);
		if (!removed)
			return fail(410, { message: 'Too late to undo. Add the place again.', errors: {} });
		const program = Effect.gen(function* () {
			const plan = yield* readPlan;
			if (!plan.locations.some((l) => l.id === removed.location.id)) {
				const restored = removed.location;
				const others = restored.isDefault
					? plan.locations.map((l) => ({ ...l, isDefault: false }))
					: plan.locations;
				const locations = [...others];
				locations.splice(Math.min(removed.index, locations.length), 0, restored);
				yield* savePlan({ ...plan, locations });
			}
			forgetRemovedPlace(cookies);
		});
		return runPlanAction(event, program, () => '/train/plan/places', true);
	},

	/** Adds a place from a server preset (or empty, for Custom), then opens it to check its gear. */
	add: async (event) => {
		const form = await event.request.formData();
		const preset = pick(
			form.get('preset'),
			['commercialGym', 'homeGym', 'bodyweight', 'custom'] as const,
			'bodyweight'
		);
		const program = Effect.gen(function* () {
			const [plan, starter] = yield* Effect.all(
				[
					readPlan,
					preset === 'custom'
						? Effect.succeed({ name: 'New place', equipment: [] as readonly string[] })
						: locationPreset(preset)
				],
				{ concurrency: 'unbounded' }
			);
			const base =
				starter.name
					.toLowerCase()
					.replace(/[^a-z0-9]+/g, '-')
					.replace(/^-|-$/g, '') || 'place';
			let id = base;
			for (let n = 2; plan.locations.some((l) => l.id === id); n++) id = `${base}-${n}`;
			yield* savePlan({
				...plan,
				locations: [
					...plan.locations,
					{
						id,
						name: starter.name,
						isDefault: plan.locations.length === 0,
						equipment: starter.equipment,
						without: [],
						sizes: unknownSizes
					}
				]
			});
			return `/train/plan/places/${encodeURIComponent(id)}`;
		});
		return runPlanAction(event, program, (to) => to, true);
	}
};
