/** `/v1/setup` contracts. */
import { Schema } from 'effect';

export const topics = [
	'place',
	'gear',
	'sizes',
	'goal',
	'loseFat',
	'days',
	'length',
	'experience',
	'pullUps',
	'pushUps',
	'limits',
	'avoidFoods',
	'cuisines',
	'foodTargets',
	'aboutYou',
	'supplements',
	'sleep'
] as const;

export const Question = Schema.Struct({
	/** The topic, `gear@<place>`, or `<kind of gear>@<place>` for its sizes. */
	id: Schema.String,
	topic: Schema.Literals(topics),
	place: Schema.NullOr(Schema.String),
	gear: Schema.NullOr(Schema.String),
	/** `open`: never asked, or asked and left. */
	state: Schema.Literals(['answered', 'open', 'skipped', 'dismissed'])
});

/** `GET /v1/setup`: every question that applies, in the order they are asked. */
export const Setup = Schema.Struct({ questions: Schema.Array(Question) });
export type Question = typeof Question.Type;
