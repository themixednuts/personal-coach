/**
 * The coach API's failures, as one discriminated union (tech design §4.2). Every call to
 * `/v1/*` fails with exactly one of these; nothing is turned into `null` silently.
 */
import { Effect, Schema } from 'effect';

/** The API could not be reached (DNS, refused connection, reset). Transient. */
export class CoachNetworkError extends Schema.TaggedError<CoachNetworkError>()(
	'CoachNetworkError',
	{
		method: Schema.String,
		path: Schema.String,
		message: Schema.String
	}
) {}

/** The call did not finish within the policy's total time (retries included). */
export class CoachTimeoutError extends Schema.TaggedError<CoachTimeoutError>()(
	'CoachTimeoutError',
	{
		method: Schema.String,
		path: Schema.String
	}
) {}

/** Any other non-2xx answer: 404, 403, 5xx… `code` is the server's error code when it sends one. */
export class CoachHttpError extends Schema.TaggedError<CoachHttpError>()('CoachHttpError', {
	method: Schema.String,
	path: Schema.String,
	status: Schema.Number,
	code: Schema.NullOr(Schema.String),
	message: Schema.String
}) {}

/**
 * 422: the input was rejected. `fields` maps a field path to its message (an error without a
 * field is under `form`); `code` is the server's reason when it sends one (e.g. `noExercises`).
 */
export class CoachValidationError extends Schema.TaggedError<CoachValidationError>()(
	'CoachValidationError',
	{
		message: Schema.String,
		fields: Schema.Record(Schema.String, Schema.String),
		code: Schema.optionalKey(Schema.String)
	}
) {}

/** 409: a version/revision conflict (or a duplicate requestId with a different body). */
export class CoachConflictError extends Schema.TaggedError<CoachConflictError>()(
	'CoachConflictError',
	{
		message: Schema.String,
		expectedRevision: Schema.NullOr(Schema.Number),
		actualRevision: Schema.NullOr(Schema.Number),
		/** The 409 body as sent (e.g. `activeSessionId` when a workout is already running). */
		details: Schema.optionalKey(Schema.Record(Schema.String, Schema.Unknown))
	}
) {}

/** A 2xx body that doesn't match its contract: the server and this app disagree. Never null. */
export class CoachDecodeError extends Schema.TaggedError<CoachDecodeError>()('CoachDecodeError', {
	method: Schema.String,
	path: Schema.String,
	message: Schema.String
}) {}

export type CoachError =
	| CoachNetworkError
	| CoachTimeoutError
	| CoachHttpError
	| CoachValidationError
	| CoachConflictError
	| CoachDecodeError;

const transientStatus = new Set([502, 503, 504]);

/** Worth retrying: the network, or a 502/503/504. Never 4xx, never a contract mismatch. */
export const isTransient = (error: CoachError) =>
	error._tag === 'CoachNetworkError' ||
	(error._tag === 'CoachHttpError' && transientStatus.has(error.status));

/** The service didn't answer usefully: unreachable, slow, or a 5xx. */
export const isUnavailable = (error: CoachError) =>
	error._tag === 'CoachNetworkError' ||
	error._tag === 'CoachTimeoutError' ||
	(error._tag === 'CoachHttpError' && error.status >= 500);

export const isNotFound = (error: CoachError) =>
	error._tag === 'CoachHttpError' && error.status === 404;

/**
 * For sources a screen can do without: unreachable, slow, 5xx or 404 read as null ("unknown").
 * A contract mismatch and every other failure still fail the program.
 */
export const whenAvailable = <A, R>(program: Effect.Effect<A, CoachError, R>) =>
	program.pipe(
		Effect.catchIf(
			(e: CoachError) => isUnavailable(e) || isNotFound(e),
			() => Effect.succeed(null)
		)
	);
