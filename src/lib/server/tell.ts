/**
 * "Tell the coach" (owner, Dec 10: context first): text, typed or transcribed, read by the
 * server's rules (`POST /v1/coach/parse`, coach-core). It never writes: each proposal carries a
 * fresh requestId and runs only when the owner confirms, through the action layer.
 */
import { Schema } from 'effect';
import { actionNames } from '#lib/actions/catalog.js';
import { send } from './effect/http.js';

const text = Schema.NullOr(Schema.String);
const Screen = Schema.NullOr(Schema.Struct({ label: Schema.String, href: Schema.String }));

/** `POST /v1/coach/parse`. */
export const ParseOutcome = Schema.Struct({
	transcript: Schema.String,
	status: Schema.Literals(['match', 'ambiguous', 'incomplete', 'noMatch']),
	rule: text,
	ruleLabel: text,
	reason: Schema.String,
	proposals: Schema.Array(
		Schema.Struct({
			tool: Schema.Literals(actionNames),
			tier: Schema.Number,
			tierName: Schema.String,
			input: Schema.Record(Schema.String, Schema.Unknown),
			line: Schema.String,
			reason: Schema.String,
			assumptions: Schema.Array(Schema.String),
			/** Where each number came from: said, an exact conversion, a labelled assumption, or stored. */
			numbers: Schema.Array(
				Schema.Struct({
					field: Schema.String,
					value: Schema.String,
					source: Schema.Literals(['text', 'conversion', 'assumed', 'stored']),
					detail: Schema.String
				})
			),
			/** The day and time it gets; no time when only its day is known. Null: it isn't of a day. */
			savedAs: Schema.NullOr(Schema.Struct({ day: Schema.String, time: text }))
		})
	),
	choices: Schema.Array(
		Schema.Struct({
			kind: Schema.Literals(['exercise', 'block', 'day', 'line', 'supplement']),
			id: Schema.String,
			label: Schema.String,
			inSession: Schema.Boolean
		})
	),
	missing: Schema.Array(Schema.String),
	screen: Screen
});
export type ParseOutcome = typeof ParseOutcome.Type;

/** Reads the text; `choice` is an id from an earlier outcome's choices. */
export const tell = (input: { text: string; choice?: string; exerciseId?: string }) =>
	send('POST', '/v1/coach/parse', input, ParseOutcome);
