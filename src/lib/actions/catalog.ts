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
export const meals = ['breakfast', 'lunch', 'dinner', 'snack'] as const;
export const blockStates = ['past', 'now', 'next', 'later', 'due'] as const;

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

/** What the owner reads when their RPE isn't on the scale; the same words as coach-core's. */
const rpeMessage = 'Enter an RPE from 1 to 10 in half steps, or leave it blank.';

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

/** Every write answers with this. `ok: false` carries a code an agent can act on. */
export const WriteResult = Schema.Struct({
	ok: Schema.Boolean,
	message: Schema.String,
	id: Schema.optionalKey(Schema.String)
});

export const AgendaOutput = Schema.Struct({
	ok: Schema.Literal(true),
	clock: Schema.String,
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
			reason: Schema.NullOr(Schema.String),
			sample: Schema.Boolean
		})
	).check(Schema.isMaxLength(20)),
	failedSources: Schema.Array(Schema.String)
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
			"Reads today's schedule: each block's id, area, title, start, state (past, now, next, later, due) and whether it is done. Use a block id with mark_schedule_block_done.",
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
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	log_training_set: action({
		name: 'log_training_set',
		title: 'Log a set',
		description:
			'Logs one set: reps for a dynamic exercise or durationSec for a hold, and the load in pounds when there is one. Give rpe only when the owner states it; never estimate it. Pass workoutSessionId to log against the workout in progress.',
		tier: 'log',
		input: Schema.Struct({
			exerciseId: Id('An exercise id, e.g. barbell-squat.'),
			reps: Schema.optionalKey(Schema.Int.check(Schema.isBetween({ minimum: 0, maximum: 500 }))),
			durationSec: Schema.optionalKey(
				Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 3600 }))
			),
			loadLb: Schema.optionalKey(Amount('Load in pounds; leave out for bodyweight.')),
			rpe: Schema.optionalKey(
				Schema.Finite.check(
					Schema.isBetween({ minimum: 1, maximum: 10 }, { message: rpeMessage }),
					Schema.isMultipleOf(0.5, { message: rpeMessage })
				).annotate({
					description:
						"The owner's own rating of perceived exertion, 1 to 10 in half steps; leave out when they gave none."
				})
			),
			workoutSessionId: Schema.optionalKey(Schema.String.check(Schema.isUUID())),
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
	log_food: action({
		name: 'log_food',
		title: 'Log food',
		description:
			'Adds a food to the diary. Give only amounts you know: leave a nutrient out when unknown, never guess 0. source says where the numbers came from.',
		tier: 'log',
		input: Schema.Struct({
			day: Schema.optionalKey(Day),
			name: Text(120, 'What was eaten.'),
			portion: Text(80, 'How much, e.g. "1 cup" or "150 g".'),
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
	add_pantry_item: action({
		name: 'add_pantry_item',
		title: 'Add to pantry',
		description:
			'Adds an item to the fridge, freezer or pantry, by name or barcode. The owner can undo it from the toast.',
		tier: 'log',
		input: Schema.Struct({
			name: Schema.optionalKey(Text(80, 'Item name. Give a name or a barcode.')),
			barcode: Schema.optionalKey(Schema.String.check(Schema.isPattern(/^\d{6,14}$/u))),
			quantity: Schema.Finite.check(Schema.isGreaterThan(0), Schema.isLessThanOrEqualTo(10_000)),
			unit: Schema.optionalKey(Text(20, 'e.g. each, g, ml, can.')),
			location: Schema.Literals(pantryLocations),
			expiresOn: Schema.optionalKey(Day),
			price: Schema.optionalKey(Schema.Struct(PricePaid)),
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
			'Records cooking the open recipe: logs the servings eaten when its nutrition is known and, if deductPantry, takes its ingredients out of the pantry. The owner confirms in the app first.',
		tier: 'confirm',
		route: /^\/food\/recipes\/[^/]+(\/cook)?$/,
		input: Schema.Struct({
			recipeId: Schema.optionalKey(Id('Defaults to the recipe on screen.')),
			servingsEaten: Schema.Finite.check(Schema.isBetween({ minimum: 0.05, maximum: 50 })),
			deductPantry: Schema.Boolean,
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
	set_pantry_quantity: action({
		name: 'set_pantry_quantity',
		title: 'Change a pantry count',
		description: 'Sets how many of a pantry item are left; 0 removes it (it can be restored).',
		tier: 'log',
		exposure: 'owner',
		input: Schema.Struct({
			id: Id('The pantry item.'),
			version: Schema.Int.check(Schema.isGreaterThanOrEqualTo(0)),
			quantity: Schema.Finite.check(
				Schema.isGreaterThanOrEqualTo(0),
				Schema.isLessThanOrEqualTo(10_000)
			),
			requestId: Schema.optionalKey(RequestId)
		})
	}),
	remove_pantry_item: action({
		name: 'remove_pantry_item',
		title: 'Remove a pantry item',
		description: 'Removes a pantry item. It can be restored.',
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
	clear_sample_leads: action({
		name: 'clear_sample_leads',
		title: 'Clear the sample leads',
		description: 'Removes every sample lead.',
		tier: 'confirm',
		exposure: 'owner',
		input: Schema.Struct({ requestId: Schema.optionalKey(RequestId) })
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
