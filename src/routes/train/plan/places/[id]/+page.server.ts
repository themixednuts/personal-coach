import { error } from '@sveltejs/kit';
import { Effect } from 'effect';
import { weightsText } from '#lib/fitness/gear.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { askAfter, correctLogged, offerFor } from '#lib/server/gear-correction.js';
import { readGear } from '#lib/server/gear-form.js';
import { rememberRemovedPlace, runPlanAction, saveSection } from '#lib/server/plan-edit.js';
import { readPlan, savePlan } from '#lib/server/plan.js';
import type { Actions, PageServerLoad } from './$types.js';

/** Opened from the Fitness Place sheet: Back and a plain Save return there. */
const returnTo = (url: URL) =>
	url.searchParams.get('from') === 'fitness' ? '/train' : '/train/plan/places';

export const load: PageServerLoad = async (event) => {
	const { params, url } = event;
	const { plan } = await event.parent();
	const index = plan.locations.findIndex((l) => l.id === params.id);
	if (index < 0) error(404, 'That place is gone.');
	const place = plan.locations[index];
	const leave = new URLSearchParams(url.searchParams);
	leave.set('was', weightsText(place.sizes));
	return {
		place,
		index,
		back: returnTo(url),
		/** What was logged with the weights from when this page was opened, once they changed. */
		offer: await runLoad(event, offerFor(place.id, url.searchParams.get('was')), {
			unavailable: 'Your plan is unavailable. Reload to try again.'
		}),
		/** From here on the weights of now count. */
		leave: `?${leave}`
	};
};

export const actions: Actions = {
	save: (event) =>
		saveSection(
			event,
			(current, form) => {
				const place = current.locations.find((l) => l.id === event.params.id);
				const gear = place && readGear(form, place);
				if (gear === null) return 'Enter weights as numbers, like 28 or 22.5.';
				const makeDefault = form.get('default') === 'on';
				return {
					...current,
					locations: current.locations.map((location) =>
						location.id === event.params.id
							? {
									...location,
									name: String(form.get('name') ?? '').trim() || location.name,
									isDefault: makeDefault || location.isDefault,
									...gear
								}
							: { ...location, isDefault: makeDefault ? false : location.isDefault }
					)
				};
			},
			(before) =>
				Effect.gen(function* () {
					const place = before.locations.find((l) => l.id === event.params.id);
					const asked = place && (yield* askAfter(event.url, place.id, place.sizes));
					return asked ?? returnTo(event.url);
				})
		),

	correct: (event) => correctLogged(event, event.params.id),

	remove: (event) => {
		const { cookies, params, url } = event;
		const program = Effect.gen(function* () {
			const plan = yield* readPlan;
			const index = plan.locations.findIndex((l) => l.id === params.id);
			// Already gone: nothing to undo.
			if (index < 0) return '/train/plan/places';
			const remaining = plan.locations.filter((l) => l.id !== params.id);
			if (remaining.length && !remaining.some((l) => l.isDefault))
				remaining[0] = { ...remaining[0], isDefault: true };
			yield* savePlan({ ...plan, locations: remaining });
			rememberRemovedPlace(cookies, url, { index, location: plan.locations[index] });
			return `/train/plan/places?removed=${encodeURIComponent(params.id)}`;
		});
		return runPlanAction(event, program, (to) => to, true);
	}
};
