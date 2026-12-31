/**
 * The action catalog: every action the app can perform for the owner, defined once (owner,
 * Dec 10: one action layer). The app's forms, "What happened?", "Tell the coach" (typed or
 * spoken), WebMCP tools and server-side agents all reach the same actions, with the same rules:
 * - the input is an Effect Schema (and the JSON Schema an agent sees is derived from it);
 * - every write carries a `requestId` (generated when the caller leaves it out);
 * - the tier says what must happen before it runs.
 *
 * Tiers:
 * - `read`: runs at once; bounded output.
 * - `log`: a reversible personal write; the app refreshes and offers Undo.
 * - `confirm`: multi-entity or destructive; runs only after the owner confirms in the app. A
 *   caller that can't show the owner a confirmation (a server-side agent) gets a proposal back.
 *
 * Client-safe: only Schema lives here. Each action's handler over CoachApi is in
 * `handlers.server.ts`; the page's `ActionExecutor` (`executor.ts`) and adapters (`#lib/webmcp`) sit on top.
 * Money actions wait for the ynab-rs proxy.
 */
import { Schema } from 'effect';

/** Literal sets the API accepts. `webmcp.test.ts` checks them against the server contracts. */
export const pantryLocations = ['fridge', 'freezer', 'pantry'] as const;
export const takings = ['used', 'threwOut'] as const;
export const dinnerKinds = ['cook', 'leftovers', 'out'] as const;
export const setKinds = ['work', 'warmup'] as const;
export const sides = ['left', 'right'] as const;
export const loadModes = ['added', 'assisted'] as const;
export const usdaSources = ['fdcFoundation', 'fdcSrLegacy'] as const;
export const careerStages = [
	'sourced',
	'applied',
	'screen',
	'interview',
	'offer',
	'closed'
] as const;
export const foodSources = ['packageLabel', 'foodDatabase', 'estimate'] as const;
export const supplementKinds = ['shake', 'supplement'] as const;
export const howOften = ['daily', 'trainingDays', 'whenever'] as const;
export const meals = ['breakfast', 'lunch', 'dinner', 'snack'] as const;
export const blockStates = ['past', 'now', 'next', 'later', 'due', 'unlogged'] as const;

export const trainingGoals = ['strength', 'muscleGrowth', 'general', 'endurance'] as const;
export const experiences = ['beginner', 'intermediate', 'advanced'] as const;
export const weekdays = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'] as const;
export const weightUnits = ['lb', 'kg'] as const;
export const gearKinds = [
	'kettlebell',
	'dumbbells',
	'barbell',
	'ezBar',
	'plasticBarbell',
	'plates',
	'weightedVest',
	'bands',
	'bench',
	'sturdyChair',
	'pullUpBar',
	'squatRack',
	'cableStation',
	'machine',
	'yogaMat',
	'medicineBall',
	'exerciseBall',
	'foamRoll'
] as const;
export const bodyAreas = [
	'lowerBack',
	'shoulder',
	'knee',
	'wristElbow',
	'hipAnkle',
	'neck'
] as const;
export const cares = ['modify', 'avoidLoading', 'none'] as const;

const RequestId = Schema.String.check(Schema.isUUID()).annotate({
	description:
		'A UUID for this write. Repeating it never duplicates the write. Generated when omitted.'
});
const Day = Schema.String.check(Schema.isPattern(/^\d{4}-\d{2}-\d{2}$/u)).annotate({
	description: 'A date, YYYY-MM-DD.'
});
const Id = (description: string) =>
	Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(120)).annotate({ description });
const Text = (max: number, description: string) =>
	Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(max)).annotate({ description });
const Amount = (description: string) =>
	Schema.Finite.check(
		Schema.isGreaterThanOrEqualTo(0),
		Schema.isLessThanOrEqualTo(100_000)
	).annotate({ description });

/** The longest a dish may take, as the Dinners screen asks it. */
const MaxMinutes = (description: string) =>
	Schema.optionalKey(
		Schema.Int.check(Schema.isBetween({ minimum: 5, maximum: 600 })).annotate({ description })
	);

/** What the owner reads when their RPE isn't on the scale; the same words as coach-core's. */
const rpeMessage = 'Enter an RPE from 1 to 10 in half steps, or leave it blank.';

const InARow = Schema.NullOr(
	Schema.Int.check(Schema.isBetween({ minimum: 0, maximum: 500 }))
).annotate({ description: 'In a row. 0 is not one yet; null is not sure.' });

/** What was paid (cents); `amount`/`unit` default to the quantity and unit added. */
const PricePaid = {
	cents: Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 10_000_000 })).annotate({
		description: 'What was paid, in cents.'
	}),
	amount: Schema.optionalKey(
		Schema.Finite.check(Schema.isGreaterThan(0), Schema.isLessThanOrEqualTo(10_000))
	),
	unit: Schema.optionalKey(Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(20)))
};

/** What was done in a set. */
const SetFields = {
	reps: Schema.optionalKey(Schema.Int.check(Schema.isBetween({ minimum: 0, maximum: 500 }))),
	durationSec: Schema.optionalKey(
		Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 3600 }))
	),
	loadLb: Schema.optionalKey(Amount('Load in pounds; leave out for bodyweight.')),
	loadKg: Schema.optionalKey(
		Schema.Finite.check(Schema.isBetween({ minimum: 0, maximum: 680 })).annotate({
			description: 'Load in kilograms, instead of loadLb.'
		})
	),
	loadMode: Schema.optionalKey(
		Schema.Literals(loadModes).annotate({
			description:
				'On a bodyweight exercise: added (a vest or belt) or assisted (taken off by a band or machine).'
		})
	),
	kind: Schema.optionalKey(
		Schema.Literals(setKinds).annotate({ description: 'warmup counts toward no total.' })
	),
	side: Schema.optionalKey(
		Schema.Literals(sides).annotate({ description: 'For a one-sided set.' })
	),
	rpe: Schema.optionalKey(
		Schema.Finite.check(
			Schema.isBetween({ minimum: 1, maximum: 10 }, { message: rpeMessage }),
			Schema.isMultipleOf(0.5, { message: rpeMessage })
		).annotate({
			description:
				"The owner's own rating of perceived exertion, 1 to 10 in half steps; leave out when they gave none."
		})
	)
};

const WorkoutInProgress = Schema.optionalKey(
	Schema.String.check(Schema.isUUID()).annotate({
		description: 'Left out: the workout in progress.'
	})
);
const InProgress = Schema.Struct({
	workoutSessionId: WorkoutInProgress,
	requestId: Schema.optionalKey(RequestId)
});

/** Every write answers with this. `ok: false` carries a code an agent can act on. */
export const WriteResult = Schema.Struct({
	ok: Schema.Boolean,
	message: Schema.String,
	id: Schema.optionalKey(Schema.String)
});

export const AgendaOutput = Schema.Struct({
	ok: Schema.Literal(true),
	today: Schema.String,
	clock: Schema.String,
	stillUpFrom: Schema.NullOr(Schema.String),
	nextActionId: Schema.NullOr(Schema.String),
	/** At most 20 blocks; titles come from the owner's own entries and imported leads. */
	blocks: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			area: Schema.String,
			title: Schema.String,
			start: Schema.String,
			state: Schema.Literals(blockStates),
			done: Schema.Boolean,
			reason: Schema.NullOr(Schema.String)
		})
	).check(Schema.isMaxLength(20)),
	failedSources: Schema.Array(Schema.String)
});

export const SetupOutput = Schema.Struct({
	ok: Schema.Literal(true),
	goal: Schema.NullOr(Schema.String),
	loseFat: Schema.NullOr(Schema.Boolean),
	targetWeightLb: Schema.NullOr(Schema.Number),
	targetDate: Schema.NullOr(Schema.String),
	days: Schema.Array(Schema.String),
	daysPerWeek: Schema.NullOr(Schema.Number),
	sessionMinutes: Schema.NullOr(Schema.Number),
	experience: Schema.NullOr(Schema.String),
	pullUps: Schema.NullOr(Schema.Number),
	pushUps: Schema.NullOr(Schema.Number),
	places: Schema.Array(
		Schema.Struct({
			name: Schema.String,
			gear: Schema.Array(Schema.String),
			weights: Schema.Array(
				Schema.Struct({
					gear: Schema.String,
					weight: Schema.Number,
					unit: Schema.String,
					count: Schema.NullOr(Schema.Number)
				})
			)
		})
	),
	limits: Schema.Array(Schema.Struct({ area: Schema.String, care: Schema.String })),
	avoidedFoods: Schema.Array(Schema.String),
	open: Schema.Array(Schema.String)
});

export const SuggestOutput = Schema.Struct({
	ok: Schema.Literal(true),
	total: Schema.Number,
	/** At most 10 ranked dishes; names come from imported recipe pages. */
	items: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			name: Schema.String,
			dishName: Schema.String,
			totalMinutes: Schema.NullOr(Schema.Number),
			haveCount: Schema.Number,
			needCount: Schema.Number,
			reasons: Schema.Array(Schema.String).check(Schema.isMaxLength(6)),
			href: Schema.String
		})
	).check(Schema.isMaxLength(10))
});

export const SupplementsOutput = Schema.Struct({
	ok: Schema.Literal(true),
	items: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			name: Schema.String,
			kind: Schema.Literals(supplementKinds),
			often: Schema.Literals(howOften),
			amount: Schema.NullOr(Schema.String),
			due: Schema.Boolean,
			taken: Schema.Array(
				Schema.Struct({ id: Schema.String, at: Schema.String, servings: Schema.Number })
			)
		})
	)
});

export const PantryOutput = Schema.Struct({
	ok: Schema.Literal(true),
	total: Schema.Number,
	/** At most 100 items, soonest date first. */
	items: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			version: Schema.Number,
			name: Schema.String,
			quantity: Schema.NullOr(Schema.Number),
			approximate: Schema.Boolean,
			unit: Schema.String,
			location: Schema.Literals(pantryLocations),
			expiresOn: Schema.NullOr(Schema.String),
			openedOn: Schema.NullOr(Schema.String),
			leftovers: Schema.Boolean
		})
	).check(Schema.isMaxLength(100))
});

export const ShoppingOutput = Schema.Struct({
	ok: Schema.Literal(true),
	items: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			name: Schema.String,
			quantity: Schema.NullOr(Schema.Number),
			unit: Schema.NullOr(Schema.String),
			/** What to pick up: "1 can". */
			buy: Schema.NullOr(Schema.String),
			recipe: Schema.NullOr(Schema.String),
			ticked: Schema.Boolean
		})
	).check(Schema.isMaxLength(100))
});

const DinnerFoods = Schema.Array(
	Schema.Struct({
		/** For shop_for_dinners. */
		food: Schema.String,
		name: Schema.String,
		buy: Schema.NullOr(Schema.String),
		dishes: Schema.Array(Schema.String).check(Schema.isMaxLength(7)),
		/** It is on the shopping list already. */
		listed: Schema.Boolean
	})
).check(Schema.isMaxLength(100));

export const DinnersOutput = Schema.Struct({
	ok: Schema.Literal(true),
	days: Schema.Array(
		Schema.Struct({
			day: Schema.String,
			/** Null: nothing fits that day. */
			kind: Schema.NullOr(Schema.Literals(dinnerKinds)),
			recipeId: Schema.NullOr(Schema.String),
			dish: Schema.NullOr(Schema.String),
			minutes: Schema.NullOr(Schema.Number),
			/** Null: nobody said how many it feeds. */
			servings: Schema.NullOr(Schema.Number),
			why: Schema.String,
			chosen: Schema.Boolean,
			done: Schema.Boolean
		})
	).check(Schema.isMaxLength(7)),
	buy: DinnerFoods,
	/** In the kitchen, but maybe not enough of it. */
	check: DinnerFoods,
	cost: Schema.Array(Schema.String).check(Schema.isMaxLength(2))
});

export const EatNowOutput = Schema.Struct({
	ok: Schema.Literal(true),
	afterWorkout: Schema.Boolean,
	/** Since the owner got up. Null: unknown, or nothing left. */
	kcalLeft: Schema.NullOr(Schema.Number),
	proteinLeftG: Schema.NullOr(Schema.Number),
	/** Some of what was eaten is only estimated: say "about". */
	leftAbout: Schema.Boolean,
	offers: Schema.Array(
		Schema.Struct({
			kind: Schema.Literals(['leftovers', 'ready', 'shake', 'cook']),
			/** For eat_leftovers, log_supplement or preview_recipe_cook. */
			id: Schema.String,
			name: Schema.String,
			portion: Schema.NullOr(Schema.String),
			proteinG: Schema.NullOr(Schema.Number),
			kcal: Schema.NullOr(Schema.Number),
			/** Those two are only estimated: say "about". */
			about: Schema.Boolean,
			why: Schema.String,
			needs: Schema.Array(Schema.String).check(Schema.isMaxLength(8))
		})
	).check(Schema.isMaxLength(12))
});

/**
 * `read`, `log` and `confirm` are the design's tiers 1, 2 and 3 (tech-design-voice §2.1).
 * Tier 4 (draft only) waits for the actions that need it.
 */
export type Tier = 'read' | 'log' | 'confirm';
export const tierNumber: Record<Tier, 1 | 2 | 3> = { read: 1, log: 2, confirm: 3 };

/**
 * `agents`: offered to WebMCP, voice and agents (the design's catalog, platform §5.2).
 * `owner`: the app's own forms only (remove a reading, step a pantry count, move a lead…),
 * with the same schema, tier and requestId rules, never offered to an agent.
 */
export type Exposure = 'agents' | 'owner';

export type ActionSpec = {
	readonly name: string;
	readonly title: string;
	readonly description: string;
	readonly tier: Tier;
	readonly exposure: Exposure;
	/** Agent-supplied or third-party text may appear in the output. */
	readonly untrusted: boolean;
	/** Null: every screen. Otherwise only while the path matches. */
	readonly route: RegExp | null;
	readonly input: Schema.Codec<unknown, unknown>;
	readonly output: Schema.Codec<unknown, unknown>;
};

const action = <I, IE, O, OE>(spec: {
	name: string;
	title: string;
	description: string;
	tier: Tier;
	exposure?: Exposure;
	untrusted?: boolean;
	route?: RegExp | null;
	input: Schema.Codec<I, IE>;
	output?: Schema.Codec<O, OE>;
}) =>
	({
		...spec,
		exposure: spec.exposure ?? 'agents',
		untrusted: spec.untrusted ?? false,
		route: spec.route ?? null,
		output: spec.output ?? WriteResult
	}) as unknown as ActionSpec & { input: Schema.Codec<I, IE> };

export const actions = {
	get_today_agenda: action({
		name: 'get_today_agenda',
		title: "Today's schedule",
		description:
			"Reads today's schedule: each block's id, area, title, start, state (past, now, next, later, due) and whether it is done, for mark_schedule_block_done. stillUpFrom: it's after midnight and the owner hasn't slept since that day, so ask which day yesterday or last night means.",
		tier: 'read',
		untrusted: true,
		// No arguments: an empty object and nothing else (an empty Struct would accept any value).
		input: Schema.Record(Schema.String, Schema.Never),
		output: AgendaOutput
	}),
	suggest_recipes: action({
		name: 'suggest_recipes',
		title: 'Suggest recipes',
		description:
			'Ranks dishes for a meal by what is in the pantry, cost, calorie fit, cuisine preference and time. Returns at most 10, each with the facts behind its rank. Nothing is estimated.',
		tier: 'read',
		untrusted: true,
		input: Schema.Struct({
			meal: Schema.optionalKey(Schema.Literals([...meals, 'any'])),
			cookNow: Schema.optionalKey(
				Schema.Boolean.annotate({ description: 'Only dishes cookable from the pantry now.' })
			),
			maxMinutes: Schema.optionalKey(
				Schema.Int.check(Schema.isBetween({ minimum: 5, maximum: 600 }))
			),
			q: Schema.optionalKey(Schema.String.check(Schema.isMaxLength(80))),
			limit: Schema.optionalKey(Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 10 })))
		}),
		output: SuggestOutput
	}),
	mark_schedule_block_done: action({
		name: 'mark_schedule_block_done',
		title: 'Mark a block done',
		description:
			"Checks a block on today's schedule off (done: true) or clears the check (done: false). Get ids from get_today_agenda.",
		tier: 'log',
		input: Schema.Struct({
			id: Id('A block id from get_today_agenda.'),
			done: Schema.Boolean,
			time: Schema.optionalKey(
				Schema.String.check(Schema.isPattern(/^\d{2}:\d{2}$/u)).annotate({
					description: 'With done: false, the time a career step was due, to bring it back.'
				})
			),
			day: Schema.optionalKey(
				Day.annotate({ description: 'With done: false, the day it was due.' })
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	log_training_set: action({
		name: 'log_training_set',
		title: 'Log a set',
		description:
			'Logs one set: reps for a dynamic exercise or durationSec for a hold, and the load when there is one. Give rpe only when the owner states it; never estimate it. Pass workoutSessionId to log against the workout in progress; there an exercise done with a weight needs one, and 0 says none.',
		tier: 'log',
		input: Schema.Struct({
			exerciseId: Id('An exercise id, e.g. barbell-squat.'),
			...SetFields,
			workoutSessionId: Schema.optionalKey(Schema.String.check(Schema.isUUID())),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	log_workout_round: action({
		name: 'log_workout_round',
		title: 'Log a round',
		description:
			"Logs the sets of one round of a superset in the workout in progress together: all of them or none, and the rest starts. Exercises done with a weight need a load; 0 says none. Never fill in a number the owner didn't give or confirm.",
		tier: 'log',
		input: Schema.Struct({
			sets: Schema.Array(
				Schema.Struct({
					exerciseId: Id('An exercise id, e.g. barbell-squat.'),
					...SetFields
				})
			).check(Schema.isMaxLength(16)),
			workoutSessionId: WorkoutInProgress,
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	pause_workout: action({
		name: 'pause_workout',
		title: 'Pause the workout',
		description: 'Pauses the workout in progress: until it goes on, no time counts as training.',
		tier: 'log',
		input: InProgress
	}),
	resume_workout: action({
		name: 'resume_workout',
		title: 'Go on with the workout',
		description: 'Goes on with a paused workout. Logging a set does too.',
		tier: 'log',
		input: InProgress
	}),
	start_rest: action({
		name: 'start_rest',
		title: 'Start a rest',
		description:
			'Starts a rest in the workout in progress. After a set or a round it starts by itself.',
		tier: 'log',
		input: InProgress
	}),
	end_rest: action({
		name: 'end_rest',
		title: 'Ready',
		description: 'Ends the rest: the owner is ready for the next set. It never ends by itself.',
		tier: 'log',
		input: InProgress
	}),
	set_rest_length: action({
		name: 'set_rest_length',
		title: 'Change the rest',
		description:
			'Changes how long to rest is suggested in the workout in progress: now, and after the sets of this exercise still to come.',
		tier: 'log',
		input: Schema.Struct({
			seconds: Schema.Int.check(Schema.isBetween({ minimum: 10, maximum: 600 })),
			workoutSessionId: WorkoutInProgress,
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	log_body_weight: action({
		name: 'log_body_weight',
		title: 'Log body weight',
		description:
			'Logs a body weight reading in pounds, measured now. The owner can undo it from the toast.',
		tier: 'log',
		input: Schema.Struct({
			weightLb: Schema.Finite.check(Schema.isBetween({ minimum: 1, maximum: 1500 })).annotate({
				description: 'Pounds, one decimal.'
			}),
			note: Schema.optionalKey(Schema.String.check(Schema.isMaxLength(200))),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	get_setup: action({
		name: 'get_setup',
		title: 'Read the setup',
		description:
			'Reads what the app knows about the owner: goal, days, session length, strength now, places with their gear and weights, limits and foods to leave out. Null is unknown, never zero. open lists the questions nobody has answered.',
		tier: 'read',
		input: Schema.Record(Schema.String, Schema.Never),
		output: SetupOutput
	}),
	set_training_profile: action({
		name: 'set_training_profile',
		title: 'Change the training profile',
		description:
			"Saves the owner's own answers: goal, losing fat, target weight and date, training days, session length, experience, and how many pull-ups or push-ups in a row. Give only what the owner said. Null means unknown or not sure.",
		tier: 'log',
		input: Schema.Struct({
			goal: Schema.optionalKey(Schema.Literals(trainingGoals)),
			loseFat: Schema.optionalKey(Schema.Boolean),
			targetWeightLb: Schema.optionalKey(
				Schema.NullOr(Schema.Finite.check(Schema.isBetween({ minimum: 1, maximum: 1500 })))
			),
			targetDate: Schema.optionalKey(Schema.NullOr(Day)),
			days: Schema.optionalKey(
				Schema.Array(Schema.Literals(weekdays))
					.check(Schema.isMaxLength(7))
					.annotate({ description: 'The days they train. Empty when they vary.' })
			),
			daysPerWeek: Schema.optionalKey(
				Schema.NullOr(Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 7 })))
			),
			sessionMinutes: Schema.optionalKey(
				Schema.NullOr(Schema.Int.check(Schema.isBetween({ minimum: 10, maximum: 180 })))
			),
			experience: Schema.optionalKey(Schema.NullOr(Schema.Literals(experiences))),
			pullUps: Schema.optionalKey(InARow),
			pushUps: Schema.optionalKey(InARow),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	set_gear: action({
		name: 'set_gear',
		title: 'Change the gear at a place',
		description:
			"Says gear is at a place (have: true) or isn't, and what it weighs. weights adds or changes the sizes given and keeps the others; count 0 takes one off. Leave place out for the usual one. Never guess a weight.",
		tier: 'log',
		input: Schema.Struct({
			place: Schema.optionalKey(Text(60, "The place's name.")),
			gear: Schema.Literals(gearKinds),
			have: Schema.optionalKey(Schema.Boolean),
			weights: Schema.optionalKey(
				Schema.Array(
					Schema.Struct({
						weight: Schema.Finite.check(Schema.isBetween({ minimum: 0.5, maximum: 300 })),
						unit: Schema.Literals(weightUnits),
						count: Schema.optionalKey(
							Schema.NullOr(
								Schema.Int.check(Schema.isBetween({ minimum: 0, maximum: 40 }))
							).annotate({
								description: 'Single pieces, so a pair is 2. Null when unknown.'
							})
						)
					})
				).check(Schema.isMaxLength(60))
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	set_body_limit: action({
		name: 'set_body_limit',
		title: 'Change a body limit',
		description:
			"Notes an area the plan should be careful with: modify goes lighter, avoidLoading leaves out exercises that load it, none ends it. The note is kept in the owner's words. This is not medical advice.",
		tier: 'log',
		input: Schema.Struct({
			area: Schema.Literals(bodyAreas),
			care: Schema.Literals(cares),
			note: Schema.optionalKey(Schema.String.check(Schema.isMaxLength(200))),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	set_exercise_target: action({
		name: 'set_exercise_target',
		title: 'Set an exercise target',
		description:
			'Sets what to reach on one exercise: reps in a row, a weight with reps, or seconds, and optionally by when. Without a number it is just something to get better at. remove: true ends it.',
		tier: 'log',
		input: Schema.Struct({
			exerciseId: Id('An exercise id, e.g. pullups.'),
			reps: Schema.optionalKey(Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 500 }))),
			weight: Schema.optionalKey(
				Schema.Finite.check(Schema.isBetween({ minimum: 0.5, maximum: 2000 }))
			),
			unit: Schema.optionalKey(Schema.Literals(weightUnits)),
			seconds: Schema.optionalKey(
				Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 3600 }))
			),
			by: Schema.optionalKey(Day),
			remove: Schema.optionalKey(Schema.Boolean),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	set_avoided_foods: action({
		name: 'set_avoided_foods',
		title: 'Change foods to leave out',
		description:
			'Adds or removes foods that recipe suggestions leave out. Groups go by id: peanuts, treeNuts, milk, eggs, fish, shellfish, gluten, soy, sesame, meat, pork, beef, alcohol. Anything else is a food by name.',
		tier: 'log',
		input: Schema.Struct({
			add: Schema.optionalKey(
				Schema.Array(Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(40))).check(
					Schema.isMaxLength(40)
				)
			),
			remove: Schema.optionalKey(
				Schema.Array(Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(40))).check(
					Schema.isMaxLength(40)
				)
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	log_food: action({
		name: 'log_food',
		title: 'Log food',
		description:
			'Adds a food to the diary. Give only amounts you know: leave a nutrient out when unknown, never guess 0. source says where the numbers came from.',
		tier: 'log',
		input: Schema.Struct({
			day: Schema.optionalKey(Day),
			name: Text(120, 'What was eaten.'),
			portion: Schema.optionalKey(
				Text(80, 'How much, e.g. "1 cup" or "150 g". Leave it out when the owner didn\'t say.')
			),
			source: Schema.Literals(foodSources).annotate({
				description: 'packageLabel, foodDatabase, or estimate (a guess the owner should check).'
			}),
			calories: Schema.optionalKey(Amount('kcal for the portion.')),
			proteinG: Schema.optionalKey(Amount('Grams of protein.')),
			carbsG: Schema.optionalKey(Amount('Grams of carbohydrate.')),
			fatG: Schema.optionalKey(Amount('Grams of fat.')),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	set_meal_share: action({
		name: 'set_meal_share',
		title: 'How much of the dish',
		description:
			'Says how much of a whole dish a meal in the diary was, for a dish nobody says the servings of: until then its calories and protein are unknown. Only as the owner said it, never a guess.',
		tier: 'log',
		input: Schema.Struct({
			share: Schema.Finite.check(Schema.isBetween({ minimum: 0.01, maximum: 1 })).annotate({
				description: '1 is all of it, 0.5 half, 0.333 a third.'
			}),
			day: Schema.optionalKey(
				Day.annotate({ description: 'The diary day, YYYY-MM-DD; today when left out.' })
			),
			entryId: Schema.optionalKey(Id('The latest meal that waits for it, when left out.')),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	list_supplements: action({
		name: 'list_supplements',
		title: 'Shakes and supplements',
		description:
			'Reads the shakes and supplements the owner takes, how much one serving is, how often, and whether it was taken since they got up. Never suggest taking, starting or raising one.',
		tier: 'read',
		input: Schema.Record(Schema.String, Schema.Never),
		output: SupplementsOutput
	}),
	log_supplement: action({
		name: 'log_supplement',
		title: 'Log a shake or supplement',
		description:
			"Logs that the owner had one of their shakes or took one of their supplements, now. A shake goes into the diary with its own values, so don't log it as a food too. Only what the owner said they had.",
		tier: 'log',
		input: Schema.Struct({
			id: Id('An id from list_supplements.'),
			servings: Schema.optionalKey(
				Schema.Finite.check(Schema.isGreaterThan(0), Schema.isLessThanOrEqualTo(20)).annotate({
					description: '1 when left out. 0.5 is half of the usual amount.'
				})
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	undo_supplement: action({
		name: 'undo_supplement',
		title: 'Take back a logged shake or supplement',
		description:
			'Takes back one time a shake or supplement was logged, also from the diary and the kitchen.',
		tier: 'log',
		input: Schema.Struct({
			id: Id('The id log_supplement answered with, or one from list_supplements.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	add_pantry_item: action({
		name: 'add_pantry_item',
		title: 'Add to pantry',
		description:
			"Adds an item to the fridge, freezer or pantry, by name or barcode. Leave quantity out when the owner didn't say how much; never guess it. The owner can undo it from the toast.",
		tier: 'log',
		input: Schema.Struct({
			name: Schema.optionalKey(Text(80, 'Item name. Give a name or a barcode.')),
			barcode: Schema.optionalKey(Schema.String.check(Schema.isPattern(/^\d{6,14}$/u))),
			quantity: Schema.optionalKey(
				Schema.Finite.check(Schema.isGreaterThan(0), Schema.isLessThanOrEqualTo(10_000)).annotate({
					description: "Leave out when it isn't known."
				})
			),
			unit: Schema.optionalKey(Text(20, 'e.g. each, g, ml, can.')),
			location: Schema.optionalKey(
				Schema.Literals(pantryLocations).annotate({
					description: 'Left out, where that food was kept last.'
				})
			),
			expiresOn: Schema.optionalKey(Day),
			price: Schema.optionalKey(Schema.Struct(PricePaid)),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	add_pantry_lines: action({
		name: 'add_pantry_lines',
		title: 'Add several to pantry',
		description:
			'Adds several items at once, one line each: "2 cans black beans", or only a name when it isn\'t known how much. Never guess an amount.',
		tier: 'log',
		input: Schema.Struct({
			lines: Schema.Array(
				Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(160))
			).check(Schema.isMaxLength(50)),
			location: Schema.optionalKey(
				Schema.Literals(pantryLocations).annotate({
					description: 'Left out, where each food was kept last.'
				})
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	list_pantry: action({
		name: 'list_pantry',
		title: 'What is in the kitchen',
		description:
			"Reads what is in the fridge, freezer and pantry, soonest date first. A null quantity means there is some, but not how much; 0 means it ran out. Use an item's id and version with set_pantry_amount or use_pantry_item.",
		tier: 'read',
		untrusted: true,
		input: Schema.Struct({
			q: Schema.optionalKey(
				Schema.String.check(Schema.isMaxLength(80)).annotate({
					description: 'Only items whose name contains this.'
				})
			),
			location: Schema.optionalKey(Schema.Literals(pantryLocations))
		}),
		output: PantryOutput
	}),
	set_pantry_amount: action({
		name: 'set_pantry_amount',
		title: 'Set how much is left',
		description:
			'Corrects how much of an item there is, as the owner says. null means some, but not how much; 0 means it ran out. Set approximate for a rough amount.',
		tier: 'log',
		input: Schema.Struct({
			id: Id('An item id from list_pantry.'),
			version: Schema.Int.check(Schema.isGreaterThanOrEqualTo(0)),
			quantity: Schema.NullOr(
				Schema.Finite.check(Schema.isGreaterThanOrEqualTo(0), Schema.isLessThanOrEqualTo(100_000))
			),
			approximate: Schema.optionalKey(Schema.Boolean),
			unit: Schema.optionalKey(Text(20, "Leave out to keep the item's unit.")),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	use_pantry_item: action({
		name: 'use_pantry_item',
		title: 'Use or throw out an item',
		description:
			'Takes some of an item out of the kitchen: used, or threwOut. Without an amount, all of it.',
		tier: 'log',
		input: Schema.Struct({
			id: Id('An item id from list_pantry.'),
			amount: Schema.optionalKey(
				Schema.Finite.check(Schema.isGreaterThan(0), Schema.isLessThanOrEqualTo(100_000)).annotate({
					description: 'Leave out for all of it.'
				})
			),
			unit: Schema.optionalKey(Text(20, "Leave out for the item's own unit.")),
			kind: Schema.Literals(takings),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	eat_leftovers: action({
		name: 'eat_leftovers',
		title: 'Eat leftovers',
		description:
			"Takes servings of leftovers and logs them to the diary with the recipe's own nutrition, when it is known.",
		tier: 'log',
		input: Schema.Struct({
			id: Id('A leftovers item id from list_pantry.'),
			servings: Schema.Finite.check(Schema.isBetween({ minimum: 0.05, maximum: 50 })),
			day: Schema.optionalKey(
				Day.annotate({ description: 'The diary day, YYYY-MM-DD; today when left out.' })
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	get_shopping_list: action({
		name: 'get_shopping_list',
		title: 'The shopping list',
		description: 'Reads the shopping list: open lines, then the ones ticked in the last day.',
		tier: 'read',
		untrusted: true,
		input: Schema.Record(Schema.String, Schema.Never),
		output: ShoppingOutput
	}),
	add_shopping_item: action({
		name: 'add_shopping_item',
		title: 'Add to the shopping list',
		description: "Adds something to buy. Leave the amount out when the owner didn't say it.",
		tier: 'log',
		input: Schema.Struct({
			name: Text(120, 'What to buy.'),
			quantity: Schema.optionalKey(
				Schema.Finite.check(Schema.isGreaterThan(0), Schema.isLessThanOrEqualTo(10_000))
			),
			unit: Schema.optionalKey(Text(20, 'e.g. each, g, can.')),
			ranOut: Schema.optionalKey(
				Schema.Boolean.annotate({
					description: 'The kitchen ran out of it; not added twice while it is listed.'
				})
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	tick_shopping_item: action({
		name: 'tick_shopping_item',
		title: 'Tick off a shopping line',
		description:
			'Ticks a line as bought, or clears the tick. Food also goes in the kitchen, where it was kept last unless a location is given.',
		tier: 'log',
		input: Schema.Struct({
			id: Id('A line id from get_shopping_list.'),
			ticked: Schema.Boolean,
			location: Schema.optionalKey(Schema.Literals(pantryLocations)),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	add_recipe_to_shopping: action({
		name: 'add_recipe_to_shopping',
		title: 'Add what a recipe is missing',
		description:
			'Adds what the open recipe needs and the kitchen lacks to the shopping list. Doing it again adds nothing twice.',
		tier: 'log',
		route: /^\/food\/recipes\/[^/]+(\/cook)?$/,
		input: Schema.Struct({
			recipeId: Schema.optionalKey(Id('Defaults to the recipe on screen.')),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	get_dinners: action({
		name: 'get_dinners',
		title: 'Dinners for the week',
		description:
			'Reads the next seven dinners, each with why, what to buy for them and what that costs as far as known. Only a suggestion until the owner chooses; null is unknown.',
		tier: 'read',
		untrusted: true,
		input: Schema.Struct({ maxMinutes: MaxMinutes('Only dishes that take no longer.') }),
		output: DinnersOutput
	}),
	what_can_i_eat: action({
		name: 'what_can_i_eat',
		title: 'What to eat now',
		description:
			'Reads what can be eaten right now, the best fit first: leftovers and ready food in the kitchen, saved shakes, and quick dishes, each with why, and what is left of the day. Null is unknown.',
		tier: 'read',
		untrusted: true,
		input: Schema.Record(Schema.String, Schema.Never),
		output: EatNowOutput
	}),
	swap_dinner: action({
		name: 'swap_dinner',
		title: 'Something else for dinner',
		description:
			'Puts another dish on one evening: the next suggestion, or the recipe given in to.',
		tier: 'log',
		input: Schema.Struct({
			day: Day,
			recipeId: Id('The recipe to swap away, from get_dinners.'),
			to: Schema.optionalKey(Id('A recipe to have instead, from suggest_recipes.')),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	skip_dinner: action({
		name: 'skip_dinner',
		title: 'Not cooking an evening',
		description:
			'Leaves an evening without a dinner to cook, or with skip false suggests one again.',
		tier: 'log',
		input: Schema.Struct({
			day: Day,
			skip: Schema.Boolean,
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	shop_for_dinners: action({
		name: 'shop_for_dinners',
		title: 'Shop for the dinners',
		description:
			"Puts foods the dinners need on the shopping list and settles on these dinners. What is listed already isn't added twice. The owner confirms first.",
		tier: 'confirm',
		input: Schema.Struct({
			foods: Schema.Array(Id('A food from buy or check of get_dinners.'))
				.check(Schema.isMaxLength(200))
				.annotate({ description: 'Which foods, from buy or check of get_dinners.' }),
			maxMinutes: MaxMinutes('The limit get_dinners was read with.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	set_recipe_servings: action({
		name: 'set_recipe_servings',
		title: 'How many a recipe feeds',
		description:
			"Keeps how many a recipe feeds when it doesn't say, so leftovers and protein can count. Only what the owner said, never an estimate. The owner confirms first.",
		tier: 'confirm',
		input: Schema.Struct({
			recipeId: Id('The recipe.'),
			servings: Schema.NullOr(
				Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 1000 }))
			).annotate({ description: 'null is not known after all.' }),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	add_career_log: action({
		name: 'add_career_log',
		title: 'Log career activity',
		description:
			'Appends an activity line to a job lead. On a lead, leadId defaults to the one open.',
		tier: 'log',
		route: /^\/career$/,
		input: Schema.Struct({
			leadId: Schema.optionalKey(Id('The lead, from the Career screen.')),
			text: Text(500, 'What happened.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	complete_recipe_cook: action({
		name: 'complete_recipe_cook',
		title: 'I cooked this',
		description:
			'Records cooking the open recipe: logs what was eaten, when known, and, if deductPantry, takes the ingredients out of the pantry. When nobody says how many it feeds, ask for share, never guess. A recipe cooked in the last hours is refused unless again is true. The owner confirms first.',
		tier: 'confirm',
		route: /^\/food\/recipes\/[^/]+(\/cook)?$/,
		input: Schema.Struct({
			recipeId: Schema.optionalKey(Id('Defaults to the recipe on screen.')),
			servingsEaten: Schema.optionalKey(
				Schema.Finite.check(Schema.isBetween({ minimum: 0.05, maximum: 50 })).annotate({
					description: '1 when left out.'
				})
			),
			share: Schema.optionalKey(
				Schema.Finite.check(Schema.isBetween({ minimum: 0.01, maximum: 1 })).annotate({
					description:
						'How much of the whole dish they ate, only as the owner said it: 1 is all, 0.5 half, 0.333 a third.'
				})
			),
			deductPantry: Schema.Boolean,
			feeds: Schema.optionalKey(
				Schema.Finite.check(Schema.isBetween({ minimum: 0.05, maximum: 100 })).annotate({
					description:
						"How many portions it made, only when the owner says so. A recipe that doesn't say keeps it."
				})
			),
			scale: Schema.optionalKey(
				Schema.Finite.check(Schema.isBetween({ minimum: 0.1, maximum: 20 })).annotate({
					description:
						"How much of the recipe was made: 2 for twice as much. Defaults to the cook under way's."
				})
			),
			again: Schema.optionalKey(
				Schema.Boolean.annotate({
					description: 'The owner cooked it a second time, not the same time twice.'
				})
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	// ---- Owner-only: the app's forms (never offered to agents) ----

	remove_body_weight: action({
		name: 'remove_body_weight',
		title: 'Remove a weight reading',
		description: 'Removes a body weight reading. It can be restored.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({ id: Id('The reading.'), requestId: Schema.optionalKey(RequestId) })
	}),
	restore_body_weight: action({
		name: 'restore_body_weight',
		title: 'Restore a weight reading',
		description: 'Brings back a removed body weight reading.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({ id: Id('The reading.'), requestId: Schema.optionalKey(RequestId) })
	}),
	update_pantry_item: action({
		name: 'update_pantry_item',
		title: 'Edit a pantry item',
		description: 'Moves an item, or changes its name, its dates or what one of it holds.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The pantry item.'),
			version: Schema.Int.check(Schema.isGreaterThanOrEqualTo(0)),
			name: Schema.optionalKey(Text(80, 'The new name.')),
			location: Schema.optionalKey(Schema.Literals(pantryLocations)),
			expiresOn: Schema.optionalKey(Schema.NullOr(Day)),
			openedOn: Schema.optionalKey(Schema.NullOr(Day)),
			each: Schema.optionalKey(
				Schema.NullOr(
					Schema.Struct({
						amount: Schema.Finite.check(
							Schema.isGreaterThan(0),
							Schema.isLessThanOrEqualTo(100_000)
						),
						unit: Text(20, 'e.g. g, ml.')
					})
				)
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	check_pantry_item: action({
		name: 'check_pantry_item',
		title: 'Still there',
		description: 'Notes that an item is still there as it was recorded.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The pantry item.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	undo_pantry_change: action({
		name: 'undo_pantry_change',
		title: 'Undo a pantry change',
		description: 'Takes back one change to a pantry item, unless something later settled it.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			event: Schema.Int.check(Schema.isGreaterThanOrEqualTo(1)),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	choose_dinner: action({
		name: 'choose_dinner',
		title: 'Choose a dinner',
		description: 'Settles what an evening is: a recipe to cook, its leftovers, or no cooking.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			day: Day,
			kind: Schema.Literals(dinnerKinds),
			recipeId: Schema.optionalKey(Id('Unless it is out.')),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	undo_recipe_cook: action({
		name: 'undo_recipe_cook',
		title: 'Undo a cook',
		description:
			'Takes a cooked meal out of the diary and puts back exactly what it took from the kitchen.',
		tier: 'confirm',
		exposure: 'owner',
		input: Schema.Struct({
			cookId: Id('The cook.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	keep_leftovers: action({
		name: 'keep_leftovers',
		title: 'Keep leftovers',
		description: 'Puts servings of a finished cook in the kitchen.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			cookId: Id('The cook.'),
			servings: Schema.Finite.check(Schema.isBetween({ minimum: 0.05, maximum: 100 })),
			location: Schema.Literals(pantryLocations),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	remove_shopping_item: action({
		name: 'remove_shopping_item',
		title: 'Remove a shopping line',
		description: 'Removes a line from the shopping list. It can be restored.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The line.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	restore_shopping_item: action({
		name: 'restore_shopping_item',
		title: 'Restore a shopping line',
		description: 'Brings back a removed shopping line.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The line.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	correct_training_set: action({
		name: 'correct_training_set',
		title: 'Correct a set',
		description:
			'Replaces what was logged for a set with what was really done, against the version shown.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The set.'),
			version: Schema.Int.check(Schema.isGreaterThanOrEqualTo(1)),
			...SetFields,
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	remove_training_set: action({
		name: 'remove_training_set',
		title: 'Remove a set',
		description: 'Removes a logged set; it counts nowhere. It can be restored.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The set.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	restore_training_set: action({
		name: 'restore_training_set',
		title: 'Restore a set',
		description: 'Brings back a removed set.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The set.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	undo_workout_round: action({
		name: 'undo_workout_round',
		title: 'Undo a round',
		description:
			'Takes back sets of a workout that were just logged together, with the rest after them.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The workout.'),
			sets: Schema.Array(Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(120))).check(
				Schema.isMaxLength(16)
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	correct_logged_weights: action({
		name: 'correct_logged_weights',
		title: 'Correct logged weights',
		description:
			'After the weight of dumbbells or kettlebells was corrected: gives the sets logged with the old one the right weight, or none, all or nothing. With workout, the one in progress gets new targets.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			place: Id('The place with that gear.'),
			changes: Schema.Array(
				Schema.Struct({
					sets: Schema.Array(
						Schema.Struct({
							id: Id('The set.'),
							version: Schema.Int.check(Schema.isGreaterThanOrEqualTo(1))
						})
					).check(Schema.isMaxLength(500)),
					weight: Schema.NullOr(
						Schema.Finite.check(Schema.isBetween({ minimum: 0, maximum: 1500 }))
					).annotate({ description: 'Null is no weight.' }),
					unit: Schema.Literals(weightUnits)
				})
			).check(Schema.isMaxLength(20)),
			workout: Schema.Boolean,
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	reopen_workout: action({
		name: 'reopen_workout',
		title: 'Reopen a workout',
		description: 'Puts a finished workout back in progress.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The workout.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	remove_workout: action({
		name: 'remove_workout',
		title: 'Remove a workout',
		description: 'Removes a workout with its sets; they count nowhere. It can be restored.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The workout.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	restore_workout: action({
		name: 'restore_workout',
		title: 'Restore a workout',
		description: 'Brings back a removed workout and the sets removed with it.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The workout.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	remove_pantry_item: action({
		name: 'remove_pantry_item',
		title: 'Remove a pantry item',
		description: 'Removes a pantry item that was never there. It can be restored.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({ id: Id('The pantry item.'), requestId: Schema.optionalKey(RequestId) })
	}),
	restore_pantry_item: action({
		name: 'restore_pantry_item',
		title: 'Restore a pantry item',
		description: 'Brings back a removed pantry item.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({ id: Id('The pantry item.'), requestId: Schema.optionalKey(RequestId) })
	}),
	add_career_lead: action({
		name: 'add_career_lead',
		title: 'Add a lead',
		description: 'Adds a job lead at the sourced stage, with an optional next step.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			company: Text(120, 'The company.'),
			role: Text(120, 'The role.'),
			next: Schema.optionalKey(Text(500, 'The next step.')),
			dueOn: Schema.optionalKey(Day),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	set_career_stage: action({
		name: 'set_career_stage',
		title: "Move a lead's stage",
		description: 'Moves a lead to another stage, against the version shown.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			leadId: Id('The lead.'),
			version: Schema.Int.check(Schema.isGreaterThanOrEqualTo(0)),
			stage: Schema.Literals(careerStages),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	set_career_next_step: action({
		name: 'set_career_next_step',
		title: "Set a lead's next step",
		description: "Sets or clears (no text) a lead's next step, against the version shown.",
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			leadId: Id('The lead.'),
			version: Schema.Int.check(Schema.isGreaterThanOrEqualTo(0)),
			text: Schema.optionalKey(Text(500, 'The step; leave out to clear.')),
			dueOn: Schema.optionalKey(Day),
			time: Schema.optionalKey(Schema.String.check(Schema.isPattern(/^\d{2}:\d{2}$/u))),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	complete_career_step: action({
		name: 'complete_career_step',
		title: 'Tick off a next step',
		description: "Logs a lead's next step as done, then clears it.",
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			leadId: Id('The lead.'),
			text: Text(500, 'The step that was done.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	reopen_career_step: action({
		name: 'reopen_career_step',
		title: 'Take back a finished step',
		description: 'Undoes complete_career_step: the step is next again and its log entry goes.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			leadId: Id('The lead.'),
			dueOn: Day,
			time: Schema.optionalKey(Schema.String.check(Schema.isPattern(/^\d{2}:\d{2}$/u))),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	delete_career_lead: action({
		name: 'delete_career_lead',
		title: 'Delete a lead',
		description: 'Deletes a lead. It can be restored.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({ leadId: Id('The lead.'), requestId: Schema.optionalKey(RequestId) })
	}),
	restore_career_lead: action({
		name: 'restore_career_lead',
		title: 'Restore a lead',
		description: 'Brings back a deleted lead.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({ leadId: Id('The lead.'), requestId: Schema.optionalKey(RequestId) })
	}),
	discard_money_change: action({
		name: 'discard_money_change',
		title: 'Discard a waiting change',
		description:
			'Discards a budget change that is waiting to sync or on the review list. It can be restored.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The waiting change.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	restore_money_change: action({
		name: 'restore_money_change',
		title: 'Restore a discarded change',
		description: 'Brings back a discarded budget change; it waits to sync again.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The waiting change.'),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	add_cash_entry: action({
		name: 'add_cash_entry',
		title: 'Add a cash entry',
		description:
			'Keeps a cash expense ("$6.40 coffee") waiting to sync with the budget until the owner picks its account, payee and category. Until then it is in no figure.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			amountCents: Schema.Int.check(
				Schema.isGreaterThanOrEqualTo(1),
				Schema.isLessThanOrEqualTo(1_000_000_000)
			),
			memo: Schema.optionalKey(Schema.String.check(Schema.isMaxLength(120))),
			spentOn: Schema.optionalKey(
				Day.annotate({ description: 'A date, YYYY-MM-DD; today when left out.' })
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	complete_cash_entry: action({
		name: 'complete_cash_entry',
		title: 'Send a cash entry to the budget',
		description:
			"Gives a waiting cash entry its account, payee and category (or Ready to Assign), then sends it to the budget, or keeps it waiting to sync if the budget can't be reached.",
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The cash entry.'),
			accountId: Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(200)),
			payee: Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(120)),
			categoryKind: Schema.Literals(['category', 'ready-to-assign']),
			categoryId: Schema.optionalKey(
				Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(200)).annotate({
					description: 'Required when categoryKind is category.'
				})
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),

	// ---- Owner-only (Wave 2A): prices paid and ingredient matches ----

	set_pantry_price: action({
		name: 'set_pantry_price',
		title: 'Add the price paid',
		description:
			'Records what was paid for a pantry item added without a price. Only real prices; nothing is estimated.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The pantry item.'),
			...PricePaid,
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	link_ingredient_food: action({
		name: 'link_ingredient_food',
		title: 'Use this USDA food',
		description:
			'Matches an ingredient to a USDA FoodData Central food, so recipes using it count its nutrition.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			ingredientId: Id('The ingredient.'),
			fdcId: Schema.Int.check(Schema.isGreaterThanOrEqualTo(1)),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	reject_ingredient_food: action({
		name: 'reject_ingredient_food',
		title: 'Not this food',
		description: 'Rejects a USDA food for an ingredient: it is unlinked and never offered again.',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			ingredientId: Id('The ingredient.'),
			fdcId: Schema.Int.check(Schema.isGreaterThanOrEqualTo(1)),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	load_usda_source: action({
		name: 'load_usda_source',
		title: 'Turn on a USDA source',
		description:
			'Turns on a USDA FoodData Central dataset and loads it on the coach server (a download).',
		tier: 'confirm',
		exposure: 'owner',
		input: Schema.Struct({
			source: Schema.Literals(usdaSources),
			version: Schema.Int.check(Schema.isGreaterThanOrEqualTo(0)),
			requestId: Schema.optionalKey(RequestId)
		})
	})
} as const;

export type ActionName = keyof typeof actions;
export const actionNames = Object.keys(actions) as ActionName[];
/** Actions offered to agents (WebMCP, voice, agent drafts). */
export const agentActions = actionNames.filter((n) => actions[n].exposure === 'agents');
/** Agent actions offered on every screen (the rest belong to one route). */
export const globalActions = agentActions.filter((n) => actions[n].route === null);

/** Strict JSON decoding: the same rules the emitted JSON Schema states (no extra keys). */
export const decodeInput = (name: ActionName, input: unknown) =>
	Schema.decodeUnknownExit(Schema.toCodecJson(actions[name].input))(input ?? {}, {
		onExcessProperty: 'error',
		errors: 'all'
	});

/** Draft 2020-12 JSON Schema for an action's input or output. */
export const jsonSchema = (schema: Schema.Top) =>
	Schema.toJsonSchemaDocument(schema, { onExcessProperty: 'error' }).schema as Record<
		string,
		unknown
	>;
