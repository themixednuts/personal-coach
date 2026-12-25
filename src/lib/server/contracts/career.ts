/** `/v1/career/*` contracts. */
import { Schema } from 'effect';

const text = Schema.NullOr(Schema.String);

export const stages = ['sourced', 'applied', 'screen', 'interview', 'offer', 'closed'] as const;

export const Lead = Schema.Struct({
	id: Schema.String,
	company: Schema.String,
	role: Schema.String,
	/** Empty when not given, like `contact.title` and `evidence.proof`. */
	location: Schema.String,
	comp: text,
	stage: Schema.Literals(stages),
	contact: Schema.NullOr(Schema.Struct({ name: Schema.String, title: Schema.String })),
	fit: text,
	evidence: Schema.Array(
		Schema.Struct({
			need: Schema.String,
			proof: Schema.String,
			strength: Schema.Literals(['strong', 'partial', 'gap']),
			guideUrl: text
		})
	),
	nextStep: Schema.NullOr(
		Schema.Struct({
			text: Schema.String,
			dueOn: Schema.String,
			time: text,
			/** "14:00 Chicago time", when it was written by another clock than this one. */
			written: Schema.optionalKey(Schema.String)
		})
	),
	log: Schema.Array(Schema.Struct({ at: Schema.String, text: Schema.String })),
	sample: Schema.Boolean,
	version: Schema.Number
});

/** `GET /v1/career/summary?today=`: leads by stage, with what's due. */
export const CareerSummary = Schema.Struct({
	today: Schema.String,
	/** The day before, while the owner is still up after midnight: what was due then isn't overdue. */
	evening: text,
	sample: Schema.Boolean,
	counts: Schema.Struct({
		active: Schema.Number,
		overdue: Schema.Number,
		dueToday: Schema.Number,
		dueWithin7Days: Schema.Number,
		gaps: Schema.Number
	}),
	stages: Schema.Array(
		Schema.Struct({
			stage: Schema.Literals(stages),
			label: Schema.String,
			count: Schema.Number,
			leads: Schema.Array(
				Schema.Struct({ ...Lead.fields, dueInDays: Schema.NullOr(Schema.Number) })
			)
		})
	)
});

/** A write that returns the lead: only its id and new version are read back. */
export const LeadRef = Schema.Struct({ id: Schema.String, version: Schema.Number });
