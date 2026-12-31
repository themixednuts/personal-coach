/** `/v1/supplements` contracts. */
import { Schema } from 'effect';
import { Water } from './body.js';

const num = Schema.NullOr(Schema.Number);
const text = Schema.NullOr(Schema.String);

/** Food values. Null is not known, never zero. */
const Values = Schema.Struct({ calories: num, proteinG: num, carbsG: num, fatG: num });

/** One thing that goes into it, for one serving. */
export const Part = Schema.Struct({
	name: Schema.String,
	amount: num,
	unit: text,
	values: Values,
	source: Schema.Literals(['packageLabel', 'foodDatabase', 'estimate']),
	productId: text,
	/** The batch in the kitchen it is taken from. */
	tub: text
});
export type Part = typeof Part.Type;

/** What the app knows something about. */
export const Substance = Schema.Literals(['creatine', 'caffeine']);
export type Substance = typeof Substance.Type;

/** Since when the owner takes creatine. */
export const Started = Schema.Union([
	Schema.Struct({ when: Schema.Literal('before') }),
	Schema.Struct({ when: Schema.Literal('on'), day: Schema.String })
]);

/** Something the owner takes, as it is sent to be kept. */
const kept = {
	name: Schema.String,
	kind: Schema.Literals(['shake', 'supplement']),
	often: Schema.Literals(['daily', 'trainingDays', 'whenever']),
	parts: Schema.Array(Part),
	/** Only for creatine. Null: not answered. */
	started: Schema.NullOr(Started)
};
export const Supplement = Schema.Struct(kept);
export type Supplement = typeof Supplement.Type;

const Item = Schema.Struct({
	...kept,
	id: Schema.String,
	version: Schema.Number,
	/** One serving, in words. */
	amount: text,
	/** Of one serving. */
	values: Values,
	holds: Schema.Array(Substance),
	/** It belongs to this day, and wasn't taken yet. */
	due: Schema.Boolean,
	/** Since the owner got up, the first one first. */
	taken: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			at: Schema.String,
			afterMidnight: Schema.Boolean,
			servings: Schema.Number,
			/** How much, when it wasn't one shake. */
			amount: text
		})
	),
	tubs: Schema.Array(
		Schema.Struct({
			itemId: Schema.String,
			name: Schema.String,
			/** Whole servings; null when that can't be told. */
			left: num,
			low: Schema.Boolean,
			onList: Schema.Boolean
		})
	)
});
export type SupplementItem = typeof Item.Type;

/** `GET /v1/supplements`. */
export const Supplements = Schema.Struct({
	/** The day the owner got up on. */
	day: Schema.String,
	items: Schema.Array(Item),
	/** Above the usual amount, in one serving or since the owner got up. */
	over: Schema.Array(Substance),
	water: Schema.NullOr(Water)
});
export type Supplements = typeof Supplements.Type;

/** `POST /v1/supplements/{id}/taken`. */
export const Taken = Schema.Struct({
	id: Schema.String,
	name: Schema.String,
	amount: text,
	at: Schema.String,
	inDiary: Schema.Boolean,
	/** It was logged before, on another screen. Nothing was added. */
	already: Schema.Boolean
});
export type Taken = typeof Taken.Type;
