/**
 * `/v1/schedule/*` contracts, hand-maintained against coach-server (tech design §4.3). Keys the
 * app doesn't read are left out; decoding ignores them.
 */
import { Schema } from 'effect';

/** `unlogged`: planned on a day that is over, and nothing says that it was done. */
export const blockStates = ['past', 'now', 'next', 'later', 'due', 'unlogged'] as const;

export const Block = Schema.Struct({
	id: Schema.NonEmptyString,
	source: Schema.NonEmptyString,
	area: Schema.NonEmptyString,
	title: Schema.NonEmptyString,
	/** A factual sub-line from stored state; null when unknown (Wave 1.2). */
	reason: Schema.NullOr(Schema.String),
	/** Finished (a workout, a career log) or checked off. */
	done: Schema.Boolean,
	/** `bill`: from the budget, and entered there, so it isn't checked off here. */
	kind: Schema.Literals(['block', 'calendarEvent', 'reminder', 'bill']),
	start: Schema.String,
	minutes: Schema.NullOr(Schema.Number),
	state: Schema.Literals(blockStates),
	action: Schema.NullOr(Schema.Struct({ label: Schema.String, href: Schema.String }))
});
export type Block = typeof Block.Type;

const OpensAt = Schema.NullOr(Schema.Struct({ label: Schema.String, href: Schema.String }));

/** `GET /v1/schedule/day`: Today's line. `evening` and `beforeBed` go by when the owner sleeps. */
export const Agenda = Schema.Struct({
	clock: Schema.String,
	blocks: Schema.Array(Block),
	nextActionId: Schema.NullOr(Schema.String),
	nextActionWhen: Schema.NullOr(Schema.String),
	remaining: Schema.Number,
	hasCurrent: Schema.Boolean,
	failedSources: Schema.Array(Schema.String),
	/** After midnight, before the owner slept: the day before, and what is still open from it. */
	evening: Schema.NullOr(Schema.Struct({ day: Schema.String, blocks: Schema.Array(Block) })),
	/** Due at a time the owner is usually asleep. */
	beforeBed: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			title: Schema.String,
			area: Schema.String,
			at: Schema.String,
			action: OpensAt
		})
	),
	/** What else makes sense now, from what is stored: at most three with what is planned. */
	ideas: Schema.Array(
		Schema.Struct({
			id: Schema.NonEmptyString,
			area: Schema.String,
			title: Schema.String,
			why: Schema.String,
			action: OpensAt
		})
	),
	/** Nothing is left today: the next day with something on it, and the first of that. */
	ahead: Schema.NullOr(Schema.Struct({ day: Schema.String, blocks: Schema.Array(Block) }))
});
export type Agenda = typeof Agenda.Type;

/** `PUT /v1/schedule/blocks/{id}/done`: the id that clears the check. */
export const BlockDone = Schema.Struct({ id: Schema.NonEmptyString });

/** `GET /v1/schedule/week?start=`: the same projection, seven days at a time. */
export const Week = Schema.Struct({
	start: Schema.String,
	end: Schema.String,
	today: Schema.String,
	days: Schema.Array(
		Schema.Struct({
			date: Schema.String,
			isToday: Schema.Boolean,
			blocks: Schema.Array(Block),
			remaining: Schema.Number,
			failedSources: Schema.Array(Schema.String)
		})
	)
});
export type Week = typeof Week.Type;

const ProposedCall = Schema.Struct({
	tool: Schema.String,
	tier: Schema.Number,
	tierName: Schema.String,
	input: Schema.Record(Schema.String, Schema.Unknown),
	line: Schema.String
});

/**
 * `GET /v1/schedule/expected?around=now` ("What happened?"): today's items expected by now that
 * aren't done. `action` is set only when every detail is stored; otherwise `why` and `screen`
 * say where to log the details. `checkOff` is always mark_schedule_block_done.
 */
export const Expected = Schema.Struct({
	around: Schema.String,
	day: Schema.String,
	items: Schema.Array(
		Schema.Struct({
			blockId: Schema.String,
			/** Today, or the evening before while the owner is still up. */
			day: Schema.String,
			area: Schema.String,
			title: Schema.String,
			start: Schema.String,
			minutes: Schema.NullOr(Schema.Number),
			state: Schema.Literals(blockStates),
			reason: Schema.NullOr(Schema.String),
			detailsKnown: Schema.Boolean,
			action: Schema.NullOr(ProposedCall),
			checkOff: ProposedCall,
			screen: Schema.NullOr(Schema.Struct({ label: Schema.String, href: Schema.String })),
			why: Schema.NullOr(Schema.String)
		})
	),
	failedSources: Schema.Array(Schema.String)
});
export type Expected = typeof Expected.Type;
