/** `/v1/nutrition/*` and `/v1/goals` contracts. */
import { Schema } from 'effect';
import { Water } from './body.js';

const num = Schema.NullOr(Schema.Number);
export const foodSources = ['packageLabel', 'foodDatabase', 'estimate'] as const;

/** All of a dish nobody says the servings of. Without a `share` its entry has no numbers. */
export const OfDish = Schema.Struct({
	calories: num,
	proteinG: num,
	carbsG: num,
	fatG: num,
	/** How much of it was eaten: 0.5 is half. Null until the owner says. */
	share: num,
	/** What they said the last times. */
	usual: num
});
export type OfDish = typeof OfDish.Type;

export const FoodEntry = Schema.Struct({
	name: Schema.NonEmptyString,
	/** Blank when the owner didn't say how much. */
	portion: Schema.String,
	source: Schema.Literals(foodSources),
	calories: num,
	proteinG: num,
	carbsG: num,
	fatG: num,
	ofDish: Schema.NullOr(OfDish)
});

/**
 * `DELETE /v1/nutrition/diary/{day}/{requestId}`: what it took out (null when already gone).
 * `PUT` the same body there to put the entry back in its place.
 */
export const RemovedFood = Schema.Struct({
	position: Schema.Number,
	entry: FoodEntry,
	/** When it was logged, and in which time zone. */
	loggedAt: Schema.NullOr(Schema.String),
	zone: Schema.NullOr(Schema.String)
});
export type RemovedFood = typeof RemovedFood.Type;

/** `GET /v1/nutrition/again`: foods from the diary, what is usual around this hour first. */
export const EatenBefore = Schema.Struct({
	...FoodEntry.fields,
	/** How often in the last 28 days. */
	times: Schema.Number,
	/** Had around this hour on several days, and not in the last hours. */
	usualNow: Schema.Boolean
});
export type EatenBefore = typeof EatenBefore.Type;
export const Again = Schema.Struct({ foods: Schema.Array(EatenBefore) });

const Nutrient = Schema.Struct({
	label: Schema.NonEmptyString,
	unit: Schema.NonEmptyString,
	target: num,
	known: num,
	/** How much of `known` is only estimated. With any, `known` and `remaining` are "about". */
	estimated: Schema.Number,
	missing: Schema.Number,
	remaining: num
});

/** `GET /v1/nutrition/diary/{day}`. Unknown amounts are null, never zero. */
export const Diary = Schema.Struct({
	entries: Schema.Array(
		Schema.Struct({
			/** What logged it: a form's or an action's id, or `cook:<id>` for a cooked meal. */
			requestId: Schema.NonEmptyString,
			/** When it was logged; null when only its day is known. */
			at: Schema.NullOr(Schema.String),
			/** After midnight, and before the owner slept. */
			afterMidnight: Schema.Boolean,
			...FoodEntry.fields
		})
	),
	/** Of the calendar day. */
	nutrients: Schema.Array(Nutrient),
	/**
	 * What was eaten from getting up to going to sleep, when that isn't what the calendar day has.
	 * The targets are for this then. `day` is the day it began on.
	 */
	whileUp: Schema.NullOr(
		Schema.Struct({
			day: Schema.String,
			/** Null when it is only known from the usual hours. */
			wokeAt: Schema.NullOr(Schema.String),
			nutrients: Schema.Array(Nutrient),
			afterMidnight: Schema.Struct({ foods: Schema.Number, calories: Nutrient })
		})
	)
});
export type Diary = typeof Diary.Type;

/** `GET /v1/goals`. */
export const Goal = Schema.Struct({
	version: Schema.Number,
	carbsG: num,
	goal: Schema.Struct({
		/** Beside the training goal. Null when the owner hasn't said. */
		loseFat: Schema.NullOr(Schema.Boolean),
		/** The weight to reach, and the day to reach it. */
		weightLb: num,
		weightBy: Schema.NullOr(Schema.String),
		heightIn: num,
		exercise: Schema.String,
		calories: num,
		proteinG: num,
		fatG: num,
		cuisinePreferences: Schema.Array(Schema.String),
		/** Never suggested: ids from `#lib/foods-avoided.js` and foods in the owner's words. */
		avoidFoods: Schema.Array(Schema.String),
		/** With the height, only for a first range of calories. */
		birthYear: num,
		sex: Schema.NullOr(Schema.Literals(['female', 'male'])),
		/** No calorie or protein numbers anywhere. */
		foodNumbersOff: Schema.Boolean,
		/** How many people dinner is for. Null until the owner says: then it is for them alone. */
		eaters: num
	})
});
export type Goal = typeof Goal.Type;

const range = { low: Schema.Number, high: Schema.Number };
const haveWant = { have: Schema.Number, want: Schema.Number };

/**
 * `GET /v1/nutrition/intake`: how much to eat, from the owner's own weight and log. Always ranges,
 * and null while there is nothing to go by.
 */
export const Intake = Schema.Struct({
	off: Schema.Boolean,
	protein: Schema.NullOr(
		Schema.Struct({
			...range,
			perKg: Schema.Tuple([Schema.Number, Schema.Number]),
			reason: Schema.Literals(['muscle', 'losingFat', 'health']),
			/** For the weight aimed for: there is no weigh-in yet, or it is the lower one. */
			byTarget: Schema.Boolean
		})
	),
	/** What keeps the weight as it is. */
	maintain: Schema.NullOr(
		Schema.Union([
			Schema.Struct({
				from: Schema.Literal('log'),
				...range,
				wholeDays: Schema.Number,
				/** Of those, the days that are partly estimated. */
				estimatedDays: Schema.Number,
				weighIns: Schema.Number,
				/** It stops the day before creatine began: later weights have its water in them. */
				until: Schema.NullOr(Schema.String)
			}),
			Schema.Struct({ from: Schema.Literal('body'), ...range })
		])
	),
	aim: Schema.NullOr(
		Schema.Struct({
			...range,
			reason: Schema.Literals(['loseFat', 'loseFatBuildMuscle', 'buildMuscle', 'keep']),
			/** It would have been lower: this is the least without a professional. */
			atFloor: Schema.Boolean
		})
	),
	/** What would make it better, the smallest thing first. */
	missing: Schema.Array(
		Schema.Union([
			Schema.Struct({ need: Schema.Literals(['weight', 'steadier', 'labels', 'aboutYou']) }),
			Schema.Struct({ need: Schema.Literals(['weighIns', 'days', 'wholeDays']), ...haveWant }),
			/** Until enough days after the first weeks of creatine. */
			Schema.Struct({ need: Schema.Literal('water'), until: Schema.String })
		])
	),
	held: Schema.NullOr(Schema.Literals(['under18', 'lowWeight'])),
	/** By the weigh-ins, once there are enough. */
	weeklyLb: num,
	/** Those weigh-ins have the first weeks of creatine in them. */
	water: Schema.NullOr(Water),
	tooFast: Schema.Boolean,
	/** What a day is planned for: the owner's own targets, else these. */
	targets: Schema.Struct({
		kcal: Schema.NullOr(Schema.Struct(range)),
		proteinG: num,
		ownKcal: Schema.Boolean,
		ownProtein: Schema.Boolean
	}),
	/** The last days with something in the diary, the latest first, without today. */
	days: Schema.Array(
		Schema.Struct({
			day: Schema.String,
			entries: Schema.Number,
			kcal: Schema.Number,
			/** Some of those are only estimated. */
			about: Schema.Boolean,
			state: Schema.Literals(['notLogged', 'partly', 'whole']),
			/** The answer to "was that everything?". */
			whole: Schema.NullOr(Schema.Boolean)
		})
	)
});
export type Intake = typeof Intake.Type;

const Amount = Schema.Struct({ quantity: Schema.Number, unit: Schema.String });
/** In the order most stores are walked. */
export const aisles = [
	'produce',
	'bakery',
	'shelves',
	'spices',
	'drinks',
	'household',
	'meat',
	'dairy',
	'frozen',
	'other'
] as const;
const Aisle = Schema.Literals(aisles);
/** Whole packages: what the owner bought before, at the last price paid, else what stores usually
 * sell. `cents` is for all of them. */
const Purchase = Schema.Struct({
	packages: Schema.Number,
	/** What one picks up: 3 lb, or 1 can. */
	package: Amount,
	/** What one of the package's units holds, where that is known. */
	holds: Schema.NullOr(Amount),
	/** Who says so, when the owner never bought one. */
	source: Schema.NullOr(Schema.String),
	approximate: Schema.Boolean,
	cents: num,
	paidOn: Schema.NullOr(Schema.String)
});
export type Purchase = typeof Purchase.Type;

const PlannedDish = Schema.Struct({
	dishId: Schema.String,
	recipeId: Schema.String,
	name: Schema.String,
	imageUrl: Schema.NullOr(Schema.String),
	totalMinutes: num,
	servings: num,
	/** The owner said how many it feeds; the recipe doesn't. */
	servingsSaid: Schema.Boolean,
	/** About what is in all of it as it is made, when nobody says how many it feeds. */
	whole: Schema.NullOr(Schema.Struct({ kcal: num, proteinG: num })),
	/** How much of it is made for who eats, for a dish to cook. */
	made: Schema.NullOr(
		Schema.Struct({
			/** Against what the recipe says: 0.5 is half of it. */
			scale: Schema.Number,
			/** "half", or null for all of it. */
			part: Schema.NullOr(Schema.String),
			/** Null when nobody says how many it feeds. */
			portions: num,
			/** Portions for the freezer. */
			freeze: Schema.Number
		})
	),
	/** What it takes most of by weight, to say how many it feeds from. */
	takes: Schema.Array(
		Schema.Struct({
			name: Schema.String,
			amount: Schema.Struct({ quantity: Schema.Number, unit: Schema.String })
		})
	),
	/** Protein and calories are worked out where the recipe leaves something open. */
	about: Schema.Boolean,
	proteinG: num,
	kcal: num
});
export type PlannedDish = typeof PlannedDish.Type;

/** `GET /v1/dinners`: the next seven days and what they need. Nothing is settled by reading it. */
export const Dinners = Schema.Struct({
	/** How many people it is for, and whether the owner said so. */
	eaters: Schema.Number,
	eatersSaid: Schema.Boolean,
	/** The USDA foods protein and calories are worked out from are here. */
	foodsKnown: Schema.Boolean,
	/** Pots for many evenings, to choose for a day with time. */
	big: Schema.Array(Schema.Struct({ dish: PlannedDish, day: Schema.String })),
	days: Schema.Array(
		Schema.Struct({
			day: Schema.String,
			trains: Schema.Boolean,
			/** Null when nothing fits. */
			kind: Schema.NullOr(Schema.Literals(['cook', 'leftovers', 'out'])),
			dish: Schema.NullOr(PlannedDish),
			why: Schema.String,
			chosen: Schema.Boolean,
			done: Schema.Boolean
		})
	),
	buy: Schema.Array(
		Schema.Struct({
			food: Schema.String,
			/** What a store calls it. */
			name: Schema.String,
			/** The recipe's own word, when that is another one. */
			said: Schema.NullOr(Schema.String),
			amount: Schema.NullOr(Amount),
			dishes: Schema.Array(Schema.String),
			aisle: Aisle,
			purchase: Schema.NullOr(Purchase),
			/** Won't keep raw until it is cooked, or more than the dishes take. */
			freeze: Schema.Boolean,
			listed: Schema.Boolean
		})
	),
	/** There, but maybe not enough or past its date by then. */
	check: Schema.Array(
		Schema.Struct({
			food: Schema.String,
			name: Schema.String,
			line: Schema.String,
			doubt: Schema.Literals(['howMuch', 'past']),
			dishes: Schema.Array(Schema.String),
			listed: Schema.Boolean
		})
	),
	cost: Schema.Struct({
		knownCents: num,
		priced: Schema.Number,
		unpriced: Schema.Number,
		oldest: Schema.NullOr(Schema.String)
	}),
	/** Left for groceries this month. Null when the budget doesn't say. */
	budgetLeftCents: num
});
export type Dinners = typeof Dinners.Type;
export type DinnerDay = Dinners['days'][number];

/** `POST /v1/dinners/list`. */
export const ListMade = Schema.Struct({ added: Schema.Number, already: Schema.Number });

/** `GET /v1/dinners/refused`: dishes never to suggest. */
export const RefusedDishes = Schema.Array(
	Schema.Struct({ dishId: Schema.String, name: Schema.String })
);

export const pantryLocations = ['fridge', 'freezer', 'pantry'] as const;

/** One batch of a food: its own amount, dates and place. */
export const PantryItem = Schema.Struct({
	id: Schema.String,
	gtin: Schema.NullOr(Schema.String),
	name: Schema.String,
	/** Batches of one food share this. */
	foodKey: Schema.NullOr(Schema.String),
	/** Null when there is some, but not how much. Zero means it ran out. */
	quantity: num,
	/** About right: a rough count, or worked out with an average weight. */
	approximate: Schema.Boolean,
	unit: Schema.String,
	/** What one unit holds, as the owner entered it: 1 can is 400 g. */
	each: Schema.NullOr(Schema.Struct({ amount: Schema.Number, unit: Schema.String })),
	location: Schema.Literals(pantryLocations),
	/** Only what the owner entered or the barcode carried. */
	expiresOn: Schema.NullOr(Schema.String),
	openedOn: Schema.NullOr(Schema.String),
	/** Leftovers: the cook they came from. */
	cookId: Schema.NullOr(Schema.String),
	addedAt: Schema.String,
	updatedAt: Schema.String,
	/** When the owner last said how much there is, or that it is still there. */
	seenAt: Schema.String,
	/** The newest line of its history: after a change, the one to undo. */
	lastEvent: num,
	deletedAt: Schema.NullOr(Schema.String),
	version: Schema.Number,
	/**
	 * What the owner paid (Wave 2A), or null. `amount unit` is what the price bought. A price
	 * taken back stays here with `deletedAt` set, and is no longer what the item cost.
	 */
	price: Schema.NullOr(
		Schema.Struct({
			id: Schema.String,
			ingredientId: Schema.String,
			cents: Schema.Number,
			amount: Schema.Number,
			unit: Schema.String,
			observedOn: Schema.String,
			deletedAt: Schema.NullOr(Schema.String)
		})
	)
});
export type PantryItem = typeof PantryItem.Type;

/** `GET /v1/library`: the data sources the owner turns on (USDA FoodData Central starts off). */
export const Library = Schema.Struct({
	sources: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			kind: Schema.String,
			name: Schema.String,
			credit: Schema.NullOr(Schema.String),
			license: Schema.NullOr(Schema.String),
			enabled: Schema.Boolean,
			status: Schema.String,
			phase: Schema.NullOr(Schema.String),
			done: Schema.NullOr(Schema.Number),
			total: Schema.NullOr(Schema.Number),
			error: Schema.NullOr(Schema.String),
			lastSuccessAt: Schema.NullOr(Schema.String),
			itemCount: Schema.NullOr(Schema.Number),
			/** How much it downloads, in megabytes, where that is known beforehand. */
			megabytes: num,
			version: Schema.Number
		})
	)
});
export type LibrarySource = (typeof Library.Type)['sources'][number];

const FdcFood = Schema.Struct({
	fdcId: Schema.Number,
	description: Schema.String,
	sourceId: Schema.String,
	category: Schema.NullOr(Schema.String),
	retired: Schema.Boolean
});
export type FdcFood = typeof FdcFood.Type;

const Ingredient = Schema.Struct({
	id: Schema.String,
	name: Schema.String,
	recipeCount: Schema.Number,
	link: Schema.NullOr(
		Schema.Struct({
			origin: Schema.Literals(['auto', 'owner']),
			decidedAt: Schema.NullOr(Schema.String),
			food: FdcFood
		})
	),
	rejectedCount: Schema.Number
});

/** `GET /v1/ingredients?status=&q=&limit=&offset=`. */
export const IngredientPage = Schema.Struct({
	total: Schema.Number,
	limit: Schema.Number,
	offset: Schema.Number,
	nextOffset: Schema.NullOr(Schema.Number),
	items: Schema.Array(Ingredient)
});

/** `GET /v1/ingredients/{id}`: the item, its candidate USDA foods and the rejected ones. */
export const IngredientDetail = Schema.Struct({
	...Ingredient.fields,
	candidates: Schema.Array(FdcFood),
	rejected: Schema.Array(FdcFood)
});
export type IngredientDetail = typeof IngredientDetail.Type;

/** `GET /v1/pantry`: soonest expiry first. */
export const Pantry = Schema.Array(PantryItem);

/** `GET /v1/pantry/{id}/history`: every change to a batch, newest first. */
export const PantryHistory = Schema.Array(
	Schema.Struct({
		seq: Schema.Number,
		kind: Schema.Literals([
			'added',
			'used',
			'cooked',
			'counted',
			'checked',
			'threwOut',
			'moved',
			'opened',
			'edited',
			'removed',
			'restored',
			'undone'
		]),
		/** As it was asked for; null when it was all of it. */
		amount: num,
		amountUnit: Schema.NullOr(Schema.String),
		/** The batch's unit then, for `before` and `after`. Null amounts weren't known. */
		unit: Schema.String,
		before: num,
		after: num,
		approximate: Schema.Boolean,
		/** How the asked amount became the batch's unit, with its source. */
		basis: Schema.NullOr(Schema.String),
		details: Schema.Array(
			Schema.Struct({
				field: Schema.Literals(['name', 'location', 'expiresOn', 'openedOn', 'each']),
				from: Schema.NullOr(Schema.String),
				to: Schema.NullOr(Schema.String)
			})
		),
		cook: Schema.NullOr(
			Schema.Struct({ id: Schema.String, recipeId: Schema.String, recipeName: Schema.String })
		),
		undoes: num,
		undone: Schema.Boolean,
		canUndo: Schema.Boolean,
		createdAt: Schema.String
	})
);
export type PantryEvent = (typeof PantryHistory.Type)[number];

/** `GET /v1/pantry/meals/{requestId}`: the leftovers a meal in the diary came from. */
export const MealSource = Schema.Struct({
	/** The line of its history to undo. */
	seq: Schema.Number,
	itemId: Schema.String,
	name: Schema.String,
	/** Why they can't go back; null when they can. */
	kept: Schema.NullOr(Schema.String)
});

/** `GET /v1/pantry/past`: each food as it was added last, newest first. */
export const PantryPast = Schema.Array(
	Schema.Struct({
		foodKey: Schema.String,
		name: Schema.String,
		quantity: num,
		unit: Schema.String,
		location: Schema.Literals(pantryLocations),
		productId: Schema.NullOr(Schema.String),
		addedAt: Schema.String,
		inKitchen: Schema.Boolean
	})
);
export type PastItem = (typeof PantryPast.Type)[number];

/** `GET /v1/pantry/bought`: groceries itemised in Money that haven't been put away. */
export const PantryBought = Schema.Array(
	Schema.Struct({
		/** Add it with this as the `requestId`, so it is put away once. */
		requestId: Schema.String,
		name: Schema.String,
		quantity: Schema.Number,
		unit: Schema.String,
		boughtOn: Schema.String
	})
);
export type BoughtItem = (typeof PantryBought.Type)[number];

export const ShoppingLine = Schema.Struct({
	id: Schema.String,
	name: Schema.String,
	/** Lines and pantry items for one food share this. */
	foodKey: Schema.String,
	quantity: num,
	unit: Schema.NullOr(Schema.String),
	reason: Schema.Literals(['recipe', 'ranOut', 'manual']),
	recipeId: Schema.NullOr(Schema.String),
	createdAt: Schema.String,
	tickedAt: Schema.NullOr(Schema.String),
	/** The pantry item ticking it made. */
	itemId: Schema.NullOr(Schema.String),
	version: Schema.Number
});

/** `GET /v1/shopping`: open lines, then those ticked in the last day. */
export const ShoppingList = Schema.Array(
	Schema.Struct({
		...ShoppingLine.fields,
		/** What a store calls it. What the owner typed stays in their words. */
		shown: Schema.String,
		/** The recipe's own word, when that is another one. */
		said: Schema.NullOr(Schema.String),
		recipeName: Schema.NullOr(Schema.String),
		/** The planned dishes that need it. */
		dishes: Schema.Array(Schema.String),
		aisle: Aisle,
		purchase: Schema.NullOr(Purchase),
		freeze: Schema.Boolean
	})
);
export type ShoppingLine = (typeof ShoppingList.Type)[number];

/** `POST /v1/shopping/recipes/{id}`: what is on the list for the recipe now. */
export const AddedLines = Schema.Struct({
	lines: Schema.Array(ShoppingLine),
	added: Schema.Number,
	/** Lines it added before that were already there. */
	already: Schema.Number
});

/** `GET /v1/eat-now`: what can be eaten right now. Nothing is logged by reading it. */
export const EatNow = Schema.Struct({
	/** The day the owner got up on: where what they eat now counts. */
	day: Schema.String,
	/** After midnight, before they slept. */
	late: Schema.Boolean,
	afterWorkout: Schema.Boolean,
	/** Of that day. Null when it isn't known, or there is nothing left of it. */
	left: Schema.Struct({
		kcal: num,
		proteinG: num,
		/** Some of what was eaten is only estimated, so what is left is too. */
		kcalAbout: Schema.Boolean,
		proteinAbout: Schema.Boolean
	}),
	offers: Schema.Array(
		Schema.Struct({
			kind: Schema.Literals(['leftovers', 'ready', 'shake', 'cook']),
			/** Of the batch in the kitchen, the shake or the recipe. */
			id: Schema.String,
			name: Schema.String,
			portion: Schema.NullOr(Schema.String),
			proteinG: num,
			kcal: num,
			/** Those numbers are worked out, not from a label or the owner. */
			about: Schema.Boolean,
			why: Schema.String,
			imageUrl: Schema.NullOr(Schema.String),
			/** What isn't in the kitchen, for a dish. */
			needs: Schema.Array(Schema.String)
		})
	)
});
export type EatNow = typeof EatNow.Type;
export type EatOffer = EatNow['offers'][number];

/** `POST /v1/pantry/{id}/eat`: a serving of leftovers, or of food that is ready to eat. */
export const EatenLeftovers = Schema.Struct({ item: PantryItem, foodLogged: Schema.Boolean });

/** `GET /v1/preferences`. `tabOrder` holds API tab ids (fitness, nutrition, finance…). */
export const VoicePreferences = Schema.Struct({
	enabled: Schema.Boolean,
	/** A Hex model id (`[a-z0-9_-]`, ≤ 80). */
	model: Schema.String,
	/** A 2–3 letter code or `auto`. */
	language: Schema.String
});
export type VoicePreferences = typeof VoicePreferences.Type;

/**
 * Read-modify-write: `PUT /v1/preferences` takes any of `tabOrder`, `pantryStaples` and `voice`
 * (itself partial) with the `version` read; each one left out keeps its value.
 */
export const Preferences = Schema.Struct({
	tabOrder: Schema.Array(Schema.String),
	pantryStaples: Schema.Array(Schema.String),
	voice: VoicePreferences,
	version: Schema.Number
});

const Nutrients = Schema.Struct({ kcal: num, proteinG: num, carbsG: num, fatG: num });

/**
 * `GET /v1/foods/barcode/{code}`: the product, cached from USDA or Open Food Facts. A source can
 * leave out anything but its own name, so a known barcode can have no product name.
 */
export const BarcodeLookup = Schema.Struct({
	product: Schema.NullOr(
		Schema.Struct({
			id: Schema.String,
			gtin: Schema.NullOr(Schema.String),
			name: Schema.NullOr(Schema.String),
			brand: Schema.NullOr(Schema.String),
			servingSize: Schema.NullOr(
				Schema.Struct({
					text: Schema.NullOr(Schema.String),
					amount: num,
					unit: Schema.NullOr(Schema.String)
				})
			),
			per100: Schema.NullOr(Nutrients),
			per100Unit: Schema.NullOr(Schema.Literals(['g', 'ml'])),
			perServing: Schema.NullOr(Nutrients),
			source: Schema.Literals(['usda', 'openFoodFacts', 'user']),
			sourceUrl: Schema.NullOr(Schema.String),
			attribution: Schema.NullOr(Schema.String)
		})
	)
});
