import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { runPlanAction } from '#lib/server/plan-edit.js';
import {
	activeSession,
	daySummary,
	locationPreset,
	readExercise,
	readPlan,
	readToday,
	savePlan,
	startSession
} from '#lib/server/plan.js';
import { today as todayDate } from '#lib/server/nutrition.js';
import { unknownSizes } from '#lib/fitness/gear.js';
import { placeEquipmentLabel } from '#lib/fitness/labels.js';
import { minuteChoices, readOverrides } from '#lib/fitness/overrides.js';
import { readAnswers, setupPresets, setupSteps, type SetupStep } from '#lib/fitness/setup.js';
import type { Actions, PageServerLoad } from './$types.js';

const unavailable = 'Workout service unavailable. Reload to try again.';

export const load: PageServerLoad = async (event) => {
	const { url } = event;
	const chosen = readOverrides(url);
	// An unreachable generator reads as "no workout" (the plan still renders); drift fails.
	const [plan, today] = await runLoad(
		event,
		Effect.all([readPlan, whenAvailable(readToday(chosen))], { concurrency: 'unbounded' }),
		{ unavailable }
	);

	// First run: no place yet, or the last step (length) right after adding one.
	const asked = setupSteps.find((s) => s === url.searchParams.get('setup'));
	const needsPlace = today?.kind === 'noLocation' || plan.locations.length === 0;
	const step: SetupStep | null = needsPlace
		? asked && asked !== 'length'
			? asked
			: 'goal'
		: asked === 'length'
			? 'length'
			: null;
	if (step) {
		// "Choose my own gear" on the place step: an empty checklist instead of the presets.
		const pickGear = step === 'place' && url.searchParams.get('gear') === '1';
		const presets =
			step === 'place' && !pickGear
				? await runLoad(
						event,
						Effect.all(
							setupPresets.map((p) => whenAvailable(locationPreset(p))),
							{ concurrency: 'unbounded' }
						)
					)
				: [];
		return {
			plan,
			chosen,
			workout: null,
			noLocation: needsPlace,
			noExercises: null,
			exercises: [],
			setup: {
				step,
				answers: readAnswers(url.searchParams),
				pickGear,
				presets: setupPresets.map((id, i) => ({
					id,
					name: presets[i]?.name ?? null,
					equipment: presets[i]?.equipment ?? null
				}))
			}
		};
	}

	const workout = today?.kind === 'workout' ? today.workout : null;
	const [details, active, summary] = await runLoad(
		event,
		Effect.all(
			[
				Effect.all(
					(workout?.exercises ?? []).map((e) => whenAvailable(readExercise(e.exerciseId))),
					{ concurrency: 'unbounded' }
				),
				whenAvailable(activeSession),
				whenAvailable(daySummary(todayDate()))
			],
			{ concurrency: 'unbounded' }
		)
	);
	return {
		plan,
		chosen,
		workout,
		noLocation: false,
		noExercises: today?.kind === 'noExercises' ? today.message : null,
		setup: null,
		// A workout in progress is resumed, not started again.
		active: active ? { id: active.id, title: active.workout.title } : null,
		// Sets logged today (null when the summary didn't answer: unknown, not zero).
		setsToday: summary ? summary.setsLogged : null,
		finishedToday: summary ? summary.finishedSessions.length > 0 : false,
		requestId: crypto.randomUUID(),
		exercises: details.map((d) =>
			d
				? {
						id: d.id,
						thumbnailUrl: d.thumbnailUrl,
						secondaryAreas: d.secondaryAreas,
						equipment: d.equipment,
						clip: d.media.some((m) => m.kind === 'video3d')
					}
				: null
		)
	};
};

export const actions: Actions = {
	/** Start workout: pins today's workout (with the chosen overrides) as a session, then opens it. */
	start: async (event) => {
		const form = await event.request.formData();
		const chosen = readOverrides(form);
		const program = startSession({
			requestId: String(form.get('requestId') ?? '') || crypto.randomUUID(),
			...(chosen.location ? { location: chosen.location } : {}),
			...(chosen.minutes ? { minutes: chosen.minutes } : {}),
			...(chosen.focus ? { focus: chosen.focus } : {})
		}).pipe(
			Effect.map((session) => session.id),
			// One workout at a time: a second Start resumes the one in progress.
			Effect.catchIf(
				(e) => e._tag === 'CoachConflictError' && typeof e.details?.activeSessionId === 'string',
				(e) =>
					Effect.succeed(
						String((e as { details?: { activeSessionId?: unknown } }).details?.activeSessionId)
					)
			)
		);
		return runAction(event, program, {
			redirectTo: (id) => `/train/workout?session=${id}`,
			redirectEnhanced: true,
			failure: (problem) => ({
				message:
					problem.status === 422 || problem.status === 409
						? problem.message
						: "Couldn't start the workout. Try again.",
				errors: {}
			})
		});
	},

	/** First run, step 3: save the answers so far together with the first place, as the default. */
	setupPlace: async (event) => {
		const form = await event.request.formData();
		const custom = form.get('preset') === 'custom';
		const preset = setupPresets.find((p) => p === form.get('preset'));
		if (!preset && !custom) return fail(422, { message: 'Choose a place.', errors: {} });
		const answers = readAnswers(form);
		// Custom: exactly the checked gear (known ids only), under the name typed.
		const name =
			String(form.get('name') ?? '')
				.trim()
				.slice(0, 40) || 'Home';
		const checked = [...new Set(form.getAll('equipment').map(String))].filter((id) =>
			Object.hasOwn(placeEquipmentLabel, id)
		);
		const program = Effect.gen(function* () {
			const [plan, starter] = yield* Effect.all(
				[readPlan, preset ? locationPreset(preset) : Effect.succeed({ name, equipment: checked })],
				{ concurrency: 'unbounded' }
			);
			let id: string =
				preset === 'commercialGym' ? 'gym' : preset === 'homeGym' ? 'home' : 'anywhere';
			if (custom) {
				// A new place every time: never fold checked gear into an existing one.
				const base =
					name
						.toLowerCase()
						.replace(/[^a-z0-9]+/g, '-')
						.replace(/^-|-$/g, '') || 'home';
				id = base;
				for (let n = 2; plan.locations.some((l) => l.id === id); n++) id = `${base}-${n}`;
			}
			yield* savePlan({
				...plan,
				goal: answers.goal ?? plan.goal,
				experience: answers.experience ?? plan.experience,
				daysPerWeek: answers.days ?? plan.daysPerWeek,
				locations: plan.locations.some((l) => l.id === id)
					? plan.locations
					: [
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
		});
		return runPlanAction(event, program, () => '/train?setup=length', true);
	},

	/** First run, step 4: session length, then today's session. */
	setupLength: async (event) => {
		const form = await event.request.formData();
		const minutes = Number(form.get('minutes'));
		if (!(minuteChoices as readonly number[]).includes(minutes))
			return fail(422, { message: 'Choose a session length.', errors: {} });
		const program = Effect.flatMap(readPlan, (plan) =>
			savePlan({ ...plan, sessionMinutes: minutes })
		);
		return runPlanAction(event, program, () => '/train', true);
	}
};
