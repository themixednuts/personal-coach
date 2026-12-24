/**
 * `/v1/recipes/*` and `/v1/cooking/*` contracts. The client-side types in `#lib/recipes.ts`
 * are these contracts' decoded types.
 */
import { Schema } from 'effect';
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
				basis: Schema.Literals(['computed', 'page', 'myPlate']),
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
	total: Schema.Number,
	limit: Schema.Number,
	offset: Schema.Number,
	nextOffset: num,
	remaining: Schema.Struct({ kcal: num, proteinG: num }),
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

/** `GET /v1/recipes/{id}`. */
export const RecipeDetail = Schema.Struct({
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
	totalMinutes: num,
	cuisine: text,
	area: text,
	sample: Schema.Boolean,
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
	version: Schema.Number
});

/** `POST /v1/recipes/import`: the new (or existing) variation. */
export const ImportedRecipe = Schema.Struct({ id: Schema.String });

const Clip = Schema.Struct({ title: Schema.String, url: Schema.String, publisher: Schema.String });

/** `GET /v1/cooking/recipes/{id}?step=`: cook mode's read model for any library recipe (Wave 1.3). */
export const CookRecipe = Schema.Struct({
	id: Schema.NonEmptyString,
	dishName: Schema.String,
	variationLabel: text,
	name: Schema.NonEmptyString,
	imageUrl: text,
	sourceName: text,
	servings: num,
	yieldText: text,
	servingSize: text,
	totalMinutes: num,
	nutrition: Nutrition,
	canLogFood: Schema.Boolean,
	ingredients: Schema.Array(
		Schema.Struct({
			position: Schema.Number,
			section: text,
			line: Schema.String,
			quantity: num,
			unit: text,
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
	clip: Schema.NullOr(Clip)
});
export type CookRecipe = typeof CookRecipe.Type;

/** `POST /v1/cooking/recipes/{id}/complete`: what was logged and what left the pantry. */
export const CookReceipt = Schema.Struct({
	recipeName: Schema.String,
	servingsEaten: Schema.Number,
	foodLogged: Schema.Boolean,
	foodSkippedReason: text,
	deductPantry: Schema.Boolean,
	pantryDeducted: Schema.Array(
		Schema.Struct({
			position: Schema.Number,
			line: Schema.String,
			itemName: Schema.String,
			deducted: Schema.Number,
			unit: Schema.String,
			remaining: Schema.Number
		})
	),
	pantrySkipped: Schema.Array(
		Schema.Struct({ position: Schema.Number, line: Schema.String, reason: Schema.String })
	)
});
export type CookReceipt = typeof CookReceipt.Type;
