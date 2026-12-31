import { runLoad } from '#lib/server/effect/sveltekit.js';
import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { saveGoalSection } from '#lib/server/goals.js';
import { readIntake } from '#lib/server/nutrition.js';
import { readSetup } from '#lib/server/setup.js';
import type { Actions, PageServerLoad } from './$types.js';

export const load: PageServerLoad = async (event) => {
	const [intake, setup] = await runLoad(
		event,
		Effect.all([whenAvailable(readIntake), whenAvailable(readSetup)], {
			concurrency: 'unbounded'
		})
	);
	return {
		intake,
		/** Height, age and sex were neither given nor turned down. */
		askAbout: setup?.questions.some((q) => q.topic === 'aboutYou' && q.state === 'open') ?? false
	};
};

/** The fields write "2,300". */
const plain = (value: FormDataEntryValue | null) => String(value ?? '').replaceAll(',', '');

export const actions: Actions = {
	save: (event) =>
		saveGoalSection(event, (input, form) => ({
			...input,
			// Switched off, the fields aren't on the page: what was in them stays.
			...(form.has('calories')
				? {
						calories: plain(form.get('calories')),
						proteinG: plain(form.get('proteinG')),
						fatG: plain(form.get('fatG'))
					}
				: {}),
			foodNumbersOff: !form.has('numbers')
		}))
};
