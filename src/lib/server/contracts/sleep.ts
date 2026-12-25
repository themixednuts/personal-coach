/** `/v1/usual-sleep` contract. */
import { Schema } from 'effect';

const text = Schema.NullOr(Schema.String);

/** Half of the nights are from `early` to `late`. */
const ClockRange = Schema.Struct({
	early: Schema.String,
	middle: Schema.String,
	late: Schema.String,
	/** `time`: `middle` says it. `range`: `early` to `late`. `varies`: no time is usual. */
	steady: Schema.Literals(['time', 'range', 'varies'])
});

/** When the owner usually sleeps, and who says so. */
export const UsualSleep = Schema.Struct({
	/** Null: nobody does yet. */
	source: Schema.NullOr(Schema.Literals(['owner', 'appleHealth', 'off'])),
	asleep: text,
	awake: text,
	/** What Apple Health says, whatever is gone by. */
	learned: Schema.NullOr(
		Schema.Struct({ asleep: ClockRange, awake: ClockRange, nights: Schema.Number })
	),
	/** Nights it has from the last six weeks. */
	nights: Schema.Number
});
export type UsualSleep = typeof UsualSleep.Type;
