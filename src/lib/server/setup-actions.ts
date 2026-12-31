/**
 * What "Tell the coach", WebMCP and agents change in the owner's setup: the same plan, goals and
 * marks the screens save. Each change gives back what it takes to undo it.
 */
import { Effect } from 'effect';
import {
	inLb,
	piecesOf,
	sizeKey,
	weightsText,
	type Piece,
	type SizedKind,
	type Unit
} from '#lib/fitness/gear.js';
import {
	dayName,
	experienceLabel,
	goalLabel,
	placeEquipmentLabel,
	regionLabel,
	severityLabel,
	weekDays
} from '#lib/fitness/labels.js';
import { targetText, type Target } from '#lib/fitness/targets.js';
import { foodName } from '#lib/foods-avoided.js';
import { CoachValidationError } from './effect/errors.js';
import { goalInput, readGoal, saveGoal } from './goals.js';
import { today } from './nutrition.js';
import {
	readExercise,
	readPlan,
	savePlan,
	type Experience,
	type Goal,
	type Location,
	type Plan,
	type Region
} from './plan.js';
import { markSetup, readSetup } from './setup.js';

const refuse = (message: string, field: string) =>
	new CoachValidationError({ message, fields: { [field]: message } });

export type ProfileInput = {
	goal?: Goal;
	loseFat?: boolean;
	targetWeightLb?: number | null;
	targetDate?: string | null;
	days?: readonly string[];
	daysPerWeek?: number | null;
	sessionMinutes?: number | null;
	experience?: Experience | null;
	pullUps?: number | null;
	pushUps?: number | null;
};

const orBlank = (value: number | null | undefined) => (value == null ? '' : String(value));

/** Saves the given answers and leaves the rest. `before` holds the same fields as they were. */
export const setProfile = (input: ProfileInput) =>
	Effect.gen(function* () {
		const said: string[] = [];
		const before: ProfileInput = {};

		const plan = yield* readPlan;
		const next: { -readonly [K in keyof Plan]: Plan[K] } = { ...plan };
		if (input.goal) {
			before.goal = plan.goal;
			next.goal = input.goal;
			said.push(goalLabel[input.goal].toLowerCase());
		}
		if (input.days) {
			before.days = plan.preferredDays;
			before.daysPerWeek = plan.daysPerWeek;
			next.preferredDays = weekDays.filter((day) => input.days?.includes(day));
			next.daysPerWeek =
				next.preferredDays.length ||
				(input.daysPerWeek ?? (input.daysPerWeek === null ? null : plan.daysPerWeek));
			said.push(next.preferredDays.map((day) => dayName[day]).join(', ') || 'days vary');
		} else if (input.daysPerWeek !== undefined) {
			before.days = plan.preferredDays;
			before.daysPerWeek = plan.daysPerWeek;
			next.daysPerWeek = input.daysPerWeek;
			if (plan.preferredDays.length !== input.daysPerWeek) next.preferredDays = [];
			said.push(`${input.daysPerWeek ?? 'unknown'} days a week`);
		}
		if (input.sessionMinutes !== undefined) {
			before.sessionMinutes = plan.sessionMinutes;
			next.sessionMinutes = input.sessionMinutes;
			said.push(`${input.sessionMinutes ?? 'unknown'} min`);
		}
		if (input.experience !== undefined) {
			before.experience = plan.experience;
			next.experience = input.experience;
			if (input.experience) said.push(experienceLabel[input.experience].toLowerCase());
		}
		for (const [move, label] of [
			['pullUps', 'pull-ups'],
			['pushUps', 'push-ups']
		] as const) {
			const reps = input[move];
			if (reps === undefined) continue;
			before[move] = plan.ability[move]?.reps ?? null;
			next.ability = { ...next.ability, [move]: { reps, answeredOn: today() } };
			said.push(reps === null ? `${label} not sure` : `${reps} ${label}`);
		}
		const body =
			input.loseFat !== undefined ||
			input.targetWeightLb !== undefined ||
			input.targetDate !== undefined;
		if (!said.length && !body) return yield* refuse('Say what to change.', 'goal');
		if (said.length) yield* savePlan(next);
		if (input.goal) yield* markSetup({ goal: 'answered' });

		if (body) {
			const goal = goalInput(yield* readGoal);
			before.loseFat = goal.loseFat ?? false;
			if (input.targetWeightLb !== undefined)
				before.targetWeightLb = goal.weightLb === '' ? null : Number(goal.weightLb);
			if (input.targetDate !== undefined) before.targetDate = goal.weightBy || null;
			yield* saveGoal({
				...goal,
				loseFat: input.loseFat ?? goal.loseFat,
				weightLb:
					input.targetWeightLb === undefined ? goal.weightLb : orBlank(input.targetWeightLb),
				weightBy: input.targetDate === undefined ? goal.weightBy : (input.targetDate ?? '')
			});
			if (input.loseFat !== undefined) said.push(input.loseFat ? 'lose fat' : 'no fat loss');
			if (input.targetWeightLb) said.push(`${input.targetWeightLb} lb`);
			if (input.targetDate) said.push(`by ${input.targetDate}`);
		}
		return { message: `Saved: ${said.join(', ')}.`, before };
	});

export type GearWeight = { weight: number; unit: Unit; count?: number | null };
export type GearInput = {
	place?: string;
	gear: string;
	have?: boolean;
	weights?: readonly GearWeight[];
};

/** Which list a kind of gear keeps its weights in. */
function withPieces(sizes: Location['sizes'], kind: SizedKind, pieces: Piece[]): Location['sizes'] {
	if (kind === 'kettlebell') return { ...sizes, kettlebells: pieces };
	if (kind === 'dumbbells') return { ...sizes, dumbbells: pieces };
	if (kind === 'plates') return { ...sizes, plates: pieces };
	if (kind === 'weightedVest') {
		const vest = pieces.at(-1);
		return { ...sizes, vest: vest ? { weight: vest.weight, unit: vest.unit, step: null } : null };
	}
	return {
		...sizes,
		bars: [
			...sizes.bars.filter((bar) => bar.kind !== kind),
			...pieces.map((piece) => ({ kind, ...piece }))
		]
	};
}

const sized = [
	'kettlebell',
	'dumbbells',
	'barbell',
	'ezBar',
	'plasticBarbell',
	'plates',
	'weightedVest'
];

/** Says one kind of gear is or isn't at a place, and adds, changes or takes off its weights. */
export const setGear = (input: GearInput) =>
	Effect.gen(function* () {
		const plan = yield* readPlan;
		const wanted = input.place?.trim().toLowerCase();
		const place = wanted
			? plan.locations.find((l) => l.id === wanted || l.name.toLowerCase() === wanted)
			: plan.locations.find((l) => l.isDefault);
		if (!place)
			return yield* refuse(
				plan.locations.length ? 'No place by that name.' : 'Add a place in Your setup first.',
				'place'
			);
		const { gear } = input;
		const weights = input.weights ?? [];
		const have = input.have ?? true;
		if (weights.length && !sized.includes(gear))
			return yield* refuse(
				`${placeEquipmentLabel[gear] ?? gear} has no weight to save.`,
				'weights'
			);

		const had = gear === 'plates' || place.equipment.includes(gear);
		const kind = gear as SizedKind;
		const pieces = sized.includes(gear) ? piecesOf(kind, place.sizes) : [];
		let now = [...pieces];
		for (const { weight, unit, count } of weights) {
			const key = sizeKey({ weight, unit });
			const old = now.find((piece) => sizeKey(piece) === key);
			now = now.filter((piece) => sizeKey(piece) !== key);
			if (count !== 0)
				now.push({ weight, unit, count: count === undefined ? (old?.count ?? null) : count });
		}
		if (!have) now = [];
		now.sort((a, b) => inLb(a) - inLb(b));

		const listed = gear !== 'plates';
		const changed: Location = {
			...place,
			equipment:
				!listed || had === have
					? place.equipment
					: have
						? [...place.equipment, gear]
						: place.equipment.filter((id) => id !== gear),
			without: !listed
				? place.without
				: have
					? place.without.filter((id) => id !== gear)
					: [...new Set([...place.without, gear])],
			sizes: sized.includes(gear)
				? {
						...withPieces(place.sizes, kind, now),
						...(gear === 'dumbbells' && !have ? { dumbbellRange: null } : {})
					}
				: gear === 'bands' && !have
					? { ...place.sizes, bands: [] }
					: place.sizes
		};
		yield* savePlan({
			...plan,
			locations: plan.locations.map((l) => (l.id === place.id ? changed : l))
		});

		const label = gear === 'plates' ? 'Plates' : (placeEquipmentLabel[gear] ?? gear);
		const list = now
			.map(
				(piece) => `${piece.count && piece.count > 1 ? `${piece.count} x ` : ''}${sizeKey(piece)}`
			)
			.join(', ');
		// Every size this touched, as it was: one that is new goes again.
		const keys = new Set([...pieces, ...now].map(sizeKey));
		const before: GearInput = {
			place: place.id,
			gear,
			have: had,
			...(had && sized.includes(gear) && keys.size
				? {
						weights: [...keys].map((key) => {
							const old = pieces.find((piece) => sizeKey(piece) === key);
							const [weight, unit] = key.split(' ');
							return { weight: Number(weight), unit: unit as Unit, count: old ? old.count : 0 };
						})
					}
				: {})
		};
		return {
			message: have
				? `${label} at ${place.name}${list ? `: ${list}` : ''}.`
				: `No ${label.toLowerCase()} at ${place.name}.`,
			// There, sets logged with a weight this took away can be corrected too.
			href: `/train/setup/gear?${new URLSearchParams({ place: place.id, from: 'setup', was: weightsText(place.sizes) })}`,
			before
		};
	});

export type LimitInput = {
	area: Region;
	care: 'modify' | 'avoidLoading' | 'none';
	note?: string;
};

export const setLimit = (input: LimitInput) =>
	Effect.gen(function* () {
		const plan = yield* readPlan;
		const old = plan.limitations.find((l) => l.region === input.area);
		const others = plan.limitations.filter((l) => l.region !== input.area);
		const { care } = input;
		const note = input.note === undefined ? (old?.note ?? null) : input.note.trim() || null;
		yield* savePlan({
			...plan,
			limitations:
				care === 'none'
					? old
						? [...others, { ...old, active: false }]
						: others
					: [...others, { region: input.area, severity: care, active: true, note }]
		});
		const before: LimitInput = {
			area: input.area,
			care: old?.active ? old.severity : 'none',
			...(old?.note ? { note: old.note } : {})
		};
		return {
			message:
				care === 'none'
					? `No limit on ${regionLabel[input.area].toLowerCase()}.`
					: `${regionLabel[input.area]}: ${severityLabel[care].toLowerCase()}.`,
			before
		};
	});

export type TargetInput = {
	exerciseId: string;
	reps?: number;
	weight?: number;
	unit?: Unit;
	seconds?: number;
	by?: string;
	remove?: boolean;
};

const asInput = (target: Target): TargetInput => ({
	exerciseId: target.exerciseId,
	...(target.measure?.kind === 'reps' ? { reps: target.measure.reps } : {}),
	...(target.measure?.kind === 'load'
		? { weight: target.measure.weight, unit: target.measure.unit, reps: target.measure.reps }
		: {}),
	...(target.measure?.kind === 'seconds' ? { seconds: target.measure.seconds } : {}),
	...(target.by ? { by: target.by } : {})
});

export const setTarget = (input: TargetInput) =>
	Effect.gen(function* () {
		const [plan, exercise] = yield* Effect.all([readPlan, readExercise(input.exerciseId)], {
			concurrency: 'unbounded'
		});
		const old = plan.targets.find((t) => t.exerciseId === exercise.id);
		const before = old ? asInput(old) : { exerciseId: exercise.id, remove: true };
		if (input.remove) {
			yield* savePlan({ ...plan, targets: plan.targets.filter((t) => t !== old) });
			return { message: `No target for ${exercise.name}.`, before };
		}
		if (input.weight !== undefined && input.reps === undefined)
			return yield* refuse('Say how many reps at that weight.', 'reps');
		const target: Target = {
			exerciseId: exercise.id,
			measure:
				input.weight !== undefined && input.reps !== undefined
					? { kind: 'load', weight: input.weight, unit: input.unit ?? plan.units, reps: input.reps }
					: input.reps !== undefined
						? { kind: 'reps', reps: input.reps }
						: input.seconds !== undefined
							? { kind: 'seconds', seconds: input.seconds }
							: null,
			by: input.by ?? null
		};
		yield* savePlan({
			...plan,
			targets: old ? plan.targets.map((t) => (t === old ? target : t)) : [...plan.targets, target]
		});
		return { message: `${exercise.name}: ${targetText(target)}.`, before };
	});

export type FoodsInput = { add?: readonly string[]; remove?: readonly string[] };

export const setAvoidedFoods = (input: FoodsInput) =>
	Effect.gen(function* () {
		if (!input.add?.length && !input.remove?.length) return yield* refuse('Name a food.', 'add');
		const goal = goalInput(yield* readGoal);
		const same = (a: string) => (b: string) => a.toLowerCase() === b.toLowerCase();
		const removed = goal.avoidFoods.filter((food) => input.remove?.some(same(food)));
		const added = (input.add ?? []).filter((food) => !goal.avoidFoods.some(same(food)));
		const avoidFoods = [...goal.avoidFoods.filter((food) => !removed.includes(food)), ...added];
		yield* saveGoal({ ...goal, avoidFoods });
		return {
			message: avoidFoods.length
				? `Leaving out ${avoidFoods.map((food) => foodName(food).toLowerCase()).join(', ')}.`
				: 'Nothing left out.',
			before: {
				...(removed.length ? { add: removed } : {}),
				...(added.length ? { remove: added } : {})
			} satisfies FoodsInput
		};
	});

/** What the app knows, and the ids of the questions still open. */
export const describeSetup = Effect.gen(function* () {
	const [plan, profile, setup] = yield* Effect.all([readPlan, readGoal, readSetup], {
		concurrency: 'unbounded'
	});
	const goal = profile.goal;
	return {
		goal: setup.questions.some((q) => q.topic === 'goal' && q.state === 'answered')
			? plan.goal
			: null,
		loseFat: goal.loseFat,
		targetWeightLb: goal.weightLb,
		targetDate: goal.weightBy,
		days: [...plan.preferredDays],
		daysPerWeek: plan.daysPerWeek,
		sessionMinutes: plan.sessionMinutes,
		experience: plan.experience,
		pullUps: plan.ability.pullUps?.reps ?? null,
		pushUps: plan.ability.pushUps?.reps ?? null,
		places: plan.locations.map((place) => ({
			name: place.name,
			gear: [...place.equipment],
			weights: sized.flatMap((kind) =>
				piecesOf(kind as SizedKind, place.sizes).map((piece) => ({
					gear: kind,
					weight: piece.weight,
					unit: piece.unit,
					count: piece.count
				}))
			)
		})),
		limits: plan.limitations
			.filter((l) => l.active)
			.map((l) => ({ area: l.region, care: l.severity })),
		avoidedFoods: [...goal.avoidFoods],
		open: setup.questions.filter((q) => q.state === 'open').map((q) => q.id)
	};
});
