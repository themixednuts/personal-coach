/**
 * `/v1/recipes/*` and `/v1/cooking/*` contracts. The client-side types in `#lib/recipes.ts`
 * are these contracts' decoded types.
 */
import { Schema } from 'effect';
import { FoodEntry, OfDish } from './food.js';
import { lessonIds } from '#lib/kitchen/lessons/index.js';
import { meals } from '#lib/recipes.js';

const num = Schema.NullOr(Schema.Number);
const text = Schema.NullOr(Schema.String);

/** Eight nutrients; each null when unknown (never zero). */
const Nutrients = Schema.Struct({
	kcal: num,
	proteinG: num,
	carbsG: num,
	fatG: num,
	fiberG: num,
	sugarG: num,
	sodiumMg: num,
	saturatedFatG: num
});

/**
 * A recipe's effective nutrition (Wave 2A, endpoints-phase-a "Recipes"): one basis, never mixed.
 * `computed` (USDA FoodData Central) lists what was counted and why the rest wasn't; partial
 * totals are "at least" values.
 */
export const Nutrition = Schema.Struct({
	basis: Schema.NullOr(Schema.Literals(['computed', 'page', 'myPlate'])),
	label: text,
	servings: num,
	perServing: Schema.NullOr(Nutrients),
	otherBasisNote: text,
	computed: Schema.Struct({
		wholeRecipe: Nutrients,
		perServing: Schema.NullOr(Nutrients),
		atLeastWholeRecipe: Nutrients,
		atLeastPerServing: Schema.NullOr(Nutrients),
		counted: Schema.Array(
			Schema.Struct({
				position: Schema.Number,
				line: Schema.String,
				food: Schema.String,
				grams: Schema.Number
			})
		),
		missing: Schema.Array(
			Schema.Struct({
				position: Schema.Number,
				line: Schema.String,
				ingredientId: text,
				reason: Schema.Literals([
					'noIngredientMatch',
					'noFdcFood',
					'noQuantity',
					'unitNeedsWeight',
					'ambiguousPortion'
				])
			})
		),
		notCounted: Schema.Array(
			Schema.Struct({ position: Schema.Number, line: Schema.String, reason: Schema.String })
		)
	})
});
export type Nutrition = typeof Nutrition.Type;

const Line = Schema.Struct({
	position: Schema.Number,
	line: Schema.String,
	/** The food as the recipe calls it. */
	name: Schema.String,
	key: text,
	state: Schema.String
});

export const Suggestion = Schema.Struct({
	dishId: Schema.String,
	dishName: Schema.String,
	variationCount: Schema.Number,
	/** The dish's best variation for this request. */
	id: Schema.String,
	variationLabel: text,
	name: Schema.String,
	imageUrl: text,
	sourceName: text,
	course: text,
	cuisine: text,
	area: text,
	servings: num,
	totalMinutes: num,
	/** Which of the foods asked for (`uses`) it needs. */
	uses: Schema.Array(Schema.String),
	/** One line: what put it here. */
	why: Schema.String,
	/** e.g. ["Have 9 of 11", "$3.20 to buy", "+38 g protein", "Dominican", "45 min"]. */
	reasons: Schema.Array(Schema.String),
	breakdown: Schema.Struct({
		haveCount: Schema.Number,
		needCount: Schema.Number,
		missing: Schema.Array(
			Schema.Struct({ ...Line.fields, costCents: Schema.optionalKey(Schema.Number) })
		),
		amountUnknown: Schema.Array(Line),
		/** Left out of coverage: optional, garnish, the owner's staples, and unmeasured to-taste lines. */
		notCounted: Schema.Array(
			Schema.Struct({
				position: Schema.Number,
				line: Schema.String,
				usage: Schema.String,
				reason: Schema.Literals(['optional', 'garnish', 'staple', 'toTaste'])
			})
		),
		costCents: num,
		pricedCents: num,
		unpricedCount: Schema.Number,
		macroFit: Schema.NullOr(
			Schema.Struct({
				kcal: num,
				proteinG: num,
				basis: Schema.Literals(['computed', 'estimated', 'page', 'myPlate']),
				fit: Schema.NullOr(Schema.Literals(['fits', 'over']))
			})
		),
		/** Instead, for a dish nobody says the servings of: `fit` holds however it is divided. */
		wholeDish: Schema.NullOr(
			Schema.Struct({
				kcal: num,
				proteinG: num,
				fit: Schema.NullOr(Schema.Literals(['fits', 'over']))
			})
		),
		preferredCuisineRank: num,
		minutes: num
	})
});

/** `GET /v1/recipes/suggest`: one ranked page. */
export const SuggestPage = Schema.Struct({
	day: Schema.String,
	/** Null when any meal was asked for. */
	meal: Schema.NullOr(Schema.Literals(meals)),
	/** Dishes that match but name a food the owner avoids. */
	leftOut: Schema.Number,
	total: Schema.Number,
	limit: Schema.Number,
	offset: Schema.Number,
	nextOffset: num,
	/** `about`: some of what was eaten is only estimated. */
	remaining: Schema.Struct({ kcal: num, proteinG: num, about: Schema.Boolean }),
	items: Schema.Array(Suggestion)
});

const Variation = Schema.Struct({
	id: Schema.String,
	name: Schema.String,
	variationLabel: text,
	sourceName: text,
	servings: num,
	totalMinutes: num
});

/** One dish in search results, with its variations. */
export const Dish = Schema.Struct({
	id: Schema.String,
	name: Schema.String,
	cuisine: text,
	primaryCourse: text,
	variationCount: Schema.Number,
	variations: Schema.Array(Variation)
});

/** `GET /v1/recipes/dishes?q=`. */
export const Dishes = Schema.Struct({ items: Schema.Array(Dish) });

/** What all of it has as written, worked out from its ingredients. */
const Estimate = Schema.Struct({
	proteinG: num,
	kcal: num,
	/** How many it feeds, when the recipe or the owner says. */
	portions: num
});

/** `GET /v1/recipes/{id}`. */
export const RecipeDetail = Schema.Struct({
	/** The foods the owner avoids that its lines name. Empty is no promise that there are none. */
	avoided: Schema.Array(Schema.String),
	id: Schema.String,
	builtIn: Schema.Boolean,
	name: Schema.String,
	dishId: Schema.String,
	dishName: Schema.String,
	variationLabel: text,
	sourceName: text,
	sourceUrl: text,
	imageUrl: text,
	servings: num,
	/** The owner said so; the recipe doesn't. */
	servingsSaid: Schema.Boolean,
	totalMinutes: num,
	cuisine: text,
	area: text,
	derivedFromRecipeId: text,
	yieldText: text,
	ingredients: Schema.Array(
		Schema.Struct({
			line: Schema.String,
			quantity: num,
			quantityMax: num,
			unit: text,
			item: text,
			note: text
		})
	),
	steps: Schema.Array(Schema.Struct({ text: Schema.String, minutes: num, section: text })),
	nutritionFromPage: Schema.NullOr(
		Schema.Struct({
			servingSize: text,
			perServing: Schema.Struct({ kcal: num, proteinG: num, carbsG: num, fatG: num })
		})
	),
	variations: Schema.Array(Variation),
	/** Effective nutrition (Wave 2A). */
	nutrition: Nutrition,
	/** Worked out from the USDA foods, when nothing above states its protein. */
	estimate: Schema.NullOr(Estimate),
	version: Schema.Number
});

/** `POST /v1/recipes/import`: the new (or existing) variation. */
export const ImportedRecipe = Schema.Struct({ id: Schema.String });

const Clip = Schema.Struct({ title: Schema.String, url: Schema.String, publisher: Schema.String });

/** A timer of a cook under way: it runs until `endsAt`, or is paused with `leftSeconds` to go. */
export const CookTimer = Schema.Struct({
	id: Schema.String,
	label: Schema.String,
	seconds: Schema.Number,
	endsAt: text,
	leftSeconds: num
});
export type CookTimer = typeof CookTimer.Type;

/** `POST /v1/cooking/recipes/{id}/start` and `PATCH /v1/cooking/cooks/{id}`. */
export const OpenCook = Schema.Struct({
	id: Schema.String,
	step: Schema.Number,
	timers: Schema.Array(CookTimer),
	/** How much of the recipe is made: 2 for twice as much. */
	scale: Schema.Number,
	startedAt: Schema.String,
	version: Schema.Number
});
export type OpenCook = typeof OpenCook.Type;

/** An amount to weigh, measure or count out; `quantityMax` is the upper end of a range. */
const Measured = Schema.Struct({ quantity: Schema.Number, quantityMax: num, unit: text });
export type Measured = typeof Measured.Type;

/** `GET /v1/cooking/recipes/{id}?step=`: cook mode's read model for any library recipe (Wave 1.3). */
export const CookRecipe = Schema.Struct({
	id: Schema.NonEmptyString,
	dishName: Schema.String,
	variationLabel: text,
	name: Schema.NonEmptyString,
	imageUrl: text,
	sourceName: text,
	servings: num,
	/** How much is made, against what the recipe says, and the servings that is. */
	scale: Schema.Number,
	servingsMade: num,
	yieldText: text,
	servingSize: text,
	totalMinutes: num,
	nutrition: Nutrition,
	/** What the diary gets when `nutrition` says nothing. */
	estimate: Schema.NullOr(Estimate),
	canLogFood: Schema.Boolean,
	/** All of what is made, when nobody says how many it feeds: they say how much of it they ate. */
	ofDish: Schema.NullOr(OfDish),
	ingredients: Schema.Array(
		Schema.Struct({
			position: Schema.Number,
			section: text,
			/** As the recipe has it. */
			line: Schema.String,
			/** What this cook needs. */
			amount: Schema.NullOr(Measured),
			item: text,
			note: text,
			usage: Schema.String,
			pantry: Schema.Struct({
				status: Schema.Literals(['have', 'short', 'none', 'amountUnknown', 'notCounted']),
				notCountedReason: Schema.NullOr(
					Schema.Literals(['optional', 'garnish', 'staple', 'toTaste'])
				),
				short: num,
				shortUnit: text
			})
		})
	),
	steps: Schema.Array(
		Schema.Struct({
			number: Schema.Number,
			section: text,
			text: Schema.String,
			cue: text,
			/** What the step uses, where its words leave no doubt; `position` is the line's. */
			ingredients: Schema.Array(
				Schema.Struct({
					position: Schema.Number,
					amount: Schema.NullOr(Measured),
					/** The step takes some of that amount. */
					part: Schema.Boolean,
					/** The step's own words give it. */
					stated: Schema.Boolean
				})
			),
			/** Its words give amounts, which are the recipe's whatever is made. */
			statesAmount: Schema.Boolean,
			/** The times the step states; `label` is null when its words don't name one. */
			timers: Schema.Array(Schema.Struct({ label: text, seconds: Schema.Number, maxSeconds: num })),
			lessons: Schema.Array(Schema.Literals(lessonIds)),
			clip: Schema.NullOr(Clip)
		})
	),
	step: Schema.Number,
	stepCount: Schema.Number,
	back: num,
	next: num,
	clip: Schema.NullOr(Clip),
	/** The cook of it under way. */
	cook: Schema.NullOr(OpenCook)
});
export type CookRecipe = typeof CookRecipe.Type;

/** `POST /v1/cooking/recipes/{id}/complete`: what was logged and what left the pantry. */
const PantryBatch = Schema.Struct({
	id: Schema.String,
	name: Schema.String,
	unit: Schema.String
});

export const CookReceipt = Schema.Struct({
	/** The cook's, to undo it or keep its leftovers. */
	id: Schema.String,
	recipeName: Schema.String,
	/** Null for a dish nobody says the servings of: `foodLogEntry.ofDish` has the share. */
	servingsEaten: num,
	/** How much was made, against what the recipe says, and the servings that was. */
	scale: Schema.Number,
	servingsMade: num,
	foodLogged: Schema.Boolean,
	foodLogEntry: Schema.NullOr(FoodEntry),
	foodSkippedReason: text,
	deductPantry: Schema.Boolean,
	pantryDeducted: Schema.Array(
		Schema.Struct({
			position: Schema.Number,
			line: Schema.String,
			itemId: Schema.String,
			itemName: Schema.String,
			deducted: Schema.Number,
			unit: Schema.String,
			remaining: Schema.Number,
			/** Worked out with an average weight; `basis` says which and from where. */
			approximate: Schema.Boolean,
			basis: text,
			/** The line gave a range; the lower amount was taken. */
			lowEnd: Schema.Boolean
		})
	),
	/** Lines that needed more than there was. */
	pantryShort: Schema.Array(
		Schema.Struct({
			position: Schema.Number,
			line: Schema.String,
			item: text,
			needed: Schema.Number,
			short: Schema.Number,
			unit: Schema.String
		})
	),
	pantrySkipped: Schema.Array(
		Schema.Struct({
			position: Schema.Number,
			line: Schema.String,
			item: text,
			/** How much of it this cook needed. */
			needed: Schema.NullOr(Measured),
			reason: Schema.String,
			/** The ones to look at, when the amount or the unit is the problem. */
			batches: Schema.Array(PantryBatch)
		})
	)
});
export type CookReceipt = typeof CookReceipt.Type;

/** `GET /v1/cooking/cooks/{id}` and `POST .../undo`: what a cook took, and what can go back. */
export const Cook = Schema.Struct({
	id: Schema.String,
	recipeId: Schema.String,
	recipeName: Schema.String,
	startedAt: Schema.String,
	finishedAt: text,
	abandonedAt: text,
	undoneAt: text,
	receipt: Schema.NullOr(CookReceipt),
	taken: Schema.Array(
		Schema.Struct({
			itemId: Schema.String,
			name: Schema.String,
			amount: Schema.Number,
			unit: Schema.String,
			approximate: Schema.Boolean,
			basis: text,
			returned: Schema.Boolean,
			/** Why it can't go back; null when it can, or did. */
			kept: text
		})
	),
	inDiary: Schema.Boolean,
	/** Some of its leftovers were eaten or thrown out, so it can't be undone. */
	leftoversUsed: Schema.Boolean
});
export type Cook = typeof Cook.Type;
