/** Posted forms decoded through Schema; failures carry per-field messages (tech design §4.2). */
import { Effect, Schema, SchemaIssue } from 'effect';
import { CoachValidationError } from './errors.js';

/** FormData as a plain record: repeated keys become arrays, single keys stay strings. */
export function formRecord(form: FormData) {
	const record: Record<string, FormDataEntryValue | FormDataEntryValue[]> = {};
	for (const key of new Set(form.keys())) {
		const values = form.getAll(key);
		record[key] = values.length > 1 ? values : values[0];
	}
	return record;
}

const formatter = SchemaIssue.makeFormatterStandardSchemaV1();

/** A Schema failure as a 422: each field path with its first message (`form` when none). */
export function validationError(schemaError: Schema.SchemaError) {
	const fields: Record<string, string> = {};
	for (const issue of formatter(schemaError.issue).issues) {
		const key = (issue.path ?? []).map(String).join('.') || 'form';
		fields[key] ??= issue.message;
	}
	return new CoachValidationError({
		message: Object.values(fields)[0] ?? 'Check the form.',
		fields
	});
}

/**
 * Decodes a posted form through a Schema. Failures are a `CoachValidationError` whose `fields`
 * map each field to its first message, so they flow out as `fail(422, …)` like the API's own.
 */
export const decodeForm =
	<A, I>(schema: Schema.Codec<A, I>) =>
	(form: FormData): Effect.Effect<A, CoachValidationError> =>
		Schema.decodeUnknownEffect(schema)(formRecord(form), { errors: 'all' }).pipe(
			Effect.mapError(validationError)
		);

/** The posted body as FormData; an unreadable body is a 422, not a crash. */
export const readForm = (request: Request) =>
	Effect.tryPromise({
		try: () => request.formData(),
		catch: () =>
			new CoachValidationError({ message: "The form couldn't be read. Try again.", fields: {} })
	});

/** Reads and decodes the posted form in one step. */
export const decodeRequest =
	<A, I>(schema: Schema.Codec<A, I>) =>
	(request: Request) =>
		Effect.flatMap(readForm(request), decodeForm(schema));

/** A text field as posted; absent reads as ''. */
export const textField = Schema.String.pipe(Schema.withDecodingDefaultKey(Effect.succeed('')));

/** The form's `requestId` when it is a UUID (so retries of the same submit are idempotent). */
export const requestIdOf = (form: FormData): { requestId?: string } => {
	const value = String(form.get('requestId') ?? '');
	return /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(value)
		? { requestId: value }
		: {};
};
