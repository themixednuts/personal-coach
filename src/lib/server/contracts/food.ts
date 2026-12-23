/** `/v1/nutrition/*` and `/v1/goals` contracts. */
import { Schema } from 'effect';

const num = Schema.NullOr(Schema.Number);
export const foodSources = ['packageLabel', 'foodDatabase', 'estimate'] as const;

const FoodEntry = Schema.Struct({
	name: Schema.NonEmptyString,
	portion: Schema.NonEmptyString,
	source: Schema.Literals(foodSources),
	calories: num,
	proteinG: num,
	carbsG: num,
	fatG: num
});

/**
 * `DELETE /v1/nutrition/diary/{day}/{requestId}`: what it took out (null when already gone).
 * `PUT` the same body there to put the entry back in its place.
 */
export const RemovedFood = Schema.Struct({ position: Schema.Number, entry: FoodEntry });
export type RemovedFood = typeof RemovedFood.Type;

/** `GET /v1/nutrition/diary/{day}`. Unknown amounts are null, never zero. */
export const Diary = Schema.Struct({
	entries: Schema.Array(
		Schema.Struct({
			/** What logged it: a form's or an action's id, or `cook:<id>` for a cooked meal. */
			requestId: Schema.NonEmptyString,
			...FoodEntry.fields
		})
	),
	nutrients: Schema.Array(
		Schema.Struct({
			label: Schema.NonEmptyString,
			unit: Schema.NonEmptyString,
			target: num,
			known: num,
			missing: Schema.Number,
			remaining: num
		})
	)
});
export type Diary = typeof Diary.Type;

/** `GET /v1/goals`. */
export const Goal = Schema.Struct({
	version: Schema.Number,
	carbsG: num,
	goal: Schema.Struct({
		weightLb: num,
		heightIn: num,
		exercise: Schema.String,
		calories: num,
		proteinG: num,
		fatG: num,
		cuisinePreferences: Schema.Array(Schema.String)
	})
});
export type Goal = typeof Goal.Type;

export const pantryLocations = ['fridge', 'freezer', 'pantry'] as const;

export const PantryItem = Schema.Struct({
	id: Schema.String,
	gtin: Schema.NullOr(Schema.String),
	name: Schema.String,
	quantity: Schema.Number,
	unit: Schema.String,
	location: Schema.Literals(pantryLocations),
	expiresOn: Schema.NullOr(Schema.String),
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
