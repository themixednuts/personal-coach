import { error } from '@sveltejs/kit';
import { Effect } from 'effect';
import { regionLabel } from '#lib/fitness/labels.js';
import { minuteChoices } from '#lib/fitness/overrides.js';
import {
	isOpen,
	isStep,
	nextOpen,
	screens,
	stepHref,
	type SetupScreen,
	type Step
} from '#lib/fitness/setup.js';
import { readWeights } from '#lib/server/body.js';
import { CoachValidationError, whenAvailable } from '#lib/server/effect/errors.js';
import { readForm } from '#lib/server/effect/form.js';
import { runLoad } from '#lib/server/effect/sveltekit.js';
import { goalInput, readGoal, saveGoal } from '#lib/server/goals.js';
import { today } from '#lib/server/nutrition.js';
import { newPlace, runPlanAction, startPlace } from '#lib/server/plan-edit.js';
import { readPlan, savePlan, type Plan } from '#lib/server/plan.js';
import { askAfter, correctLogged, offerFor } from '#lib/server/gear-correction.js';
import { readGear } from '#lib/server/gear-form.js';
import { markSetup, readSetup, type Mark } from '#lib/server/setup.js';
import type { Actions, PageServerLoad, RequestEvent } from './$types.js';

/** Where a question asked on its own goes back to. Without one, setup goes on to the next. */
const origins: Record<string, { href: string; label: string }> = {
	setup: { href: '/more/setup', label: 'Your setup' },
	goals: { href: '/goals', label: 'Goals' },
	train: { href: '/train', label: 'Train' }
};
const originOf = (url: URL) => {
	const from = url.searchParams.get('from') ?? '';
	return Object.hasOwn(origins, from) ? { from, ...origins[from] } : null;
};

const at = (event: { params: { step: string }; url: URL }) => {
	const { step } = event.params;
	if (!isStep(step)) error(404, 'No such question.');
	return { step, place: event.url.searchParams.get('place') };
};

export const load: PageServerLoad = async (event) => {
	const here = at(event);
	const [plan, setup] = await runLoad(
		event,
		Effect.all([readPlan, readSetup], { concurrency: 'unbounded' }),
		{ unavailable: 'Setup unavailable. Reload to try again.' }
	);
	const all = screens(setup.questions);
	const index = all.findIndex((s) => s.step === here.step && s.place === here.place);
	if (index < 0) error(404, 'That question is gone.');
	const place = plan.locations.find((l) => l.id === here.place) ?? null;
	const [goal, weights] =
		here.step === 'goal'
			? await runLoad(
					event,
					Effect.all([readGoal, whenAvailable(readWeights(1))], { concurrency: 'unbounded' }),
					{ unavailable: 'Goals unavailable. Reload to try again.' }
				)
			: [null, null];
	const offer =
		here.step === 'gear' && place
			? await runLoad(event, offerFor(place.id, event.url.searchParams.get('was')), {
					unavailable: 'Setup unavailable. Reload to try again.'
				})
			: null;
	const origin = originOf(event.url);
	const previous = all[index - 1];
	const asked = all.map((screen) => !isOpen(screen));
	// The first place, unless it has no gear or is a gym, adds the question what is there.
	if (!plan.locations.length) asked.push(false);
	return {
		step: here.step,
		place,
		plan,
		goal: goal?.goal ?? null,
		weightNow: weights?.entries[0]?.weightLb ?? null,
		today: today(),
		origin,
		/** What was logged with the weights from before, and where it goes on without a change. */
		offer,
		leave: goOn(event, here, setup.questions),
		back:
			origin ??
			(previous
				? { href: stepHref(previous), label: 'Back' }
				: {
						href: plan.locations.length ? '/train' : '/',
						label: plan.locations.length ? 'Train' : 'Today'
					}),
		/** Every screen in order: whether it is behind you, and which this is. */
		progress: { asked, index, left: asked.filter((done, i) => !done || i === index).length },
		/** Pull-ups are only asked where there is a bar. */
		hasBar: setup.questions.some((q) => q.topic === 'pullUps')
	};
};

const refuse = (message: string) => new CoachValidationError({ message, fields: {} });

const number = (form: FormData, name: string) => {
	const text = String(form.get(name) ?? '').trim();
	return /^\d{1,4}$/.test(text) ? Number(text) : null;
};

const days = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'];

type Saved = {
	plan?: Plan;
	marks?: Record<string, Mark | null>;
	next?: { step: Step; place: string };
};

/** What one answer changes. */
const answer = (step: Step, placeId: string | null, form: FormData, plan: Plan) =>
	Effect.gen(function* (): Effect.fn.Return<Saved, CoachValidationError, never> {
		switch (step) {
			case 'days': {
				const preferredDays = days.filter((day) => form.getAll('day').includes(day));
				const daysPerWeek = preferredDays.length || number(form, 'days');
				if (!daysPerWeek) return yield* refuse('Pick your days, or how many a week.');
				return { plan: { ...plan, preferredDays, daysPerWeek } };
			}
			case 'length': {
				const minutes = number(form, 'minutes');
				if (!minutes || !(minuteChoices as readonly number[]).includes(minutes))
					return yield* refuse('Choose a session length.');
				return { plan: { ...plan, sessionMinutes: minutes } };
			}
			case 'experience': {
				const experience = (['beginner', 'intermediate', 'advanced'] as const).find(
					(level) => level === form.get('experience')
				);
				if (!experience) return yield* refuse('Choose one.');
				return { plan: { ...plan, experience } };
			}
			case 'ability': {
				// Left empty is "not sure": a workout finds out.
				const ability = { ...plan.ability };
				for (const move of ['pullUps', 'pushUps'] as const)
					if (form.has(move)) ability[move] = { reps: number(form, move), answeredOn: today() };
				return { plan: { ...plan, ability } };
			}
			case 'limits': {
				const limitations = (Object.keys(regionLabel) as (keyof typeof regionLabel)[]).flatMap(
					(region) =>
						form.getAll('region').includes(region)
							? [
									{
										region,
										severity:
											form.get(`severity:${region}`) === 'avoidLoading'
												? ('avoidLoading' as const)
												: ('modify' as const),
										active: true,
										note: String(form.get(`note:${region}`) ?? '').trim() || null
									}
								]
							: []
				);
				return {
					plan: { ...plan, limitations },
					marks: { limits: limitations.length ? null : 'answered' }
				};
			}
			case 'gear': {
				const index = plan.locations.findIndex((l) => l.id === placeId);
				if (index < 0) return yield* refuse('That place is gone.');
				const gear = readGear(form, plan.locations[index]);
				if (!gear) return yield* refuse('Enter weights as numbers, like 28 or 22.5.');
				const units = new Set(
					[...gear.sizes.kettlebells, ...gear.sizes.dumbbells].map((piece) => piece.unit)
				);
				return {
					plan: {
						...plan,
						// Whoever picks their bells in kg reads the app in kg.
						units: units.size === 1 ? [...units][0] : plan.units,
						locations: plan.locations.map((l, i) => (i === index ? { ...l, ...gear } : l))
					}
				};
			}
			default:
				return {};
		}
	});

/** After a save: weights left blank are asked again where a workout needs them, not here. */
const settle = (screen: { step: Step; place: string | null }, marks: Record<string, Mark | null>) =>
	Effect.gen(function* () {
		const setup = yield* readSetup;
		const here = screens(setup.questions).find(
			(s) => s.step === screen.step && s.place === screen.place
		);
		const left = Object.fromEntries(
			(here?.questions ?? [])
				.filter((q) => q.state === 'open' && !(q.id in marks))
				.map((q) => [q.id, 'skipped' as const])
		);
		const all = { ...left, ...marks };
		return Object.keys(all).length ? yield* markSetup(all) : setup;
	});

const goOn = (
	event: Pick<RequestEvent, 'url'>,
	here: { step: Step; place: string | null },
	questions: Parameters<typeof screens>[0]
) => {
	const origin = originOf(event.url);
	if (origin) return origin.href;
	const next: SetupScreen | undefined = nextOpen(screens(questions), here);
	return next ? stepHref(next) : '/train';
};

export const actions: Actions = {
	save: (event) => {
		const here = at(event);
		const program = Effect.gen(function* () {
			const form = yield* readForm(event.request);
			const plan = yield* readPlan;

			if (here.step === 'place') {
				const kind = (['homeGym', 'commercialGym', 'bodyweight'] as const).find(
					(p) => p === form.get('preset')
				);
				if (!kind) return yield* refuse('Choose a place.');
				const starter = yield* startPlace(kind);
				const known = plan.locations.find((l) => l.name === starter.name);
				const place = known ?? newPlace(plan, starter);
				if (!known) yield* savePlan({ ...plan, locations: [...plan.locations, place] });
				const marks = kind === 'bodyweight' ? { [`gear@${place.id}`]: 'answered' as const } : {};
				const setup = yield* settle(here, marks);
				return goOn(event, here, setup.questions);
			}

			if (here.step === 'goal') {
				const goal = (['strength', 'muscleGrowth', 'general', 'endurance'] as const).find(
					(g) => g === form.get('goal')
				);
				if (!goal) return yield* refuse('Choose a goal.');
				const loseFat = form.get('loseFat') === 'on';
				const input = goalInput(yield* readGoal);
				yield* saveGoal({
					...input,
					loseFat,
					...(loseFat
						? {
								weightLb: String(form.get('weightLb') ?? '').trim(),
								weightBy: String(form.get('weightBy') ?? '')
							}
						: {})
				});
				yield* savePlan({ ...plan, goal });
				const setup = yield* settle(here, { goal: 'answered' });
				return goOn(event, here, setup.questions);
			}

			const saved = yield* answer(here.step, here.place, form, plan);
			if (saved.plan) yield* savePlan(saved.plan);
			const setup = yield* settle(here, saved.marks ?? {});
			const before = here.step === 'gear' && plan.locations.find((l) => l.id === here.place);
			const asked = before && (yield* askAfter(event.url, before.id, before.sizes));
			return asked || goOn(event, here, setup.questions);
		});
		return runPlanAction(event, program, (to) => to, true);
	},

	correct: (event) => correctLogged(event, at(event).place ?? ''),

	/** Leaves it for later: it is asked once more where a workout needs it. */
	skip: (event) => {
		const here = at(event);
		const program = Effect.gen(function* () {
			const plan = yield* readPlan;
			// Without a place there is no workout, so skipping it means one with no gear, to change later.
			const place =
				here.step === 'place' && !plan.locations.length
					? newPlace(plan, { name: 'Anywhere', equipment: [] })
					: null;
			if (place) yield* savePlan({ ...plan, locations: [place] });
			const setup = yield* settle(here, place ? { [`gear@${place.id}`]: 'skipped' } : {});
			return goOn(event, here, setup.questions);
		});
		return runPlanAction(event, program, (to) => to, true);
	},

	/** Never asked again. It can still be answered in Your setup. */
	never: (event) => {
		const here = at(event);
		const program = Effect.gen(function* () {
			const all = screens((yield* readSetup).questions);
			// "Don't ask" about everything left ends what is open; a single one, also what was skipped.
			const left = event.url.searchParams.has('all')
				? all.flatMap((s) => s.questions).filter((q) => q.state === 'open')
				: (all.find((s) => s.step === here.step && s.place === here.place)?.questions ?? []).filter(
						(q) => q.state !== 'answered'
					);
			if (left.length)
				yield* markSetup(Object.fromEntries(left.map((q) => [q.id, 'dismissed' as const])));
			return originOf(event.url)?.href ?? '/train';
		});
		return runPlanAction(event, program, (to) => to, true);
	}
};
