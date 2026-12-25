/**
 * `CoachApi`: every `/v1/*` call goes through here (tech design §4.2).
 *
 * - Built on effect's `HttpClient`; the boundary runs it with the request's abort signal
 *   (interrupting the fiber aborts the fetch).
 * - Sends `Accept: application/json`, `X-Request-Id`, the time zone of the device that asks
 *   (`X-Coach-Zone`) and, when configured, the internal token.
 * - Retries only safe calls (GET/HEAD, or a write whose body carries a `requestId`) on network
 *   errors and 502/503/504, with jittered exponential backoff; never 4xx. One hard timeout
 *   covers all attempts.
 * - Decodes 2xx bodies through a Schema contract; a mismatch is a `CoachDecodeError`.
 * - `stream` is the exception for binary relays (media, photos): any status comes back as a
 *   web `Response`, the body is never buffered, and only the caller's abort limits it.
 */
import { Context, Effect, Layer, Option, Redacted, Schedule, Schema, Stream } from 'effect';
import { HttpClient, HttpClientRequest, HttpClientResponse } from 'effect/http';
import { CallZone, CoachConfig } from './config.js';
import {
	CoachConflictError,
	CoachDecodeError,
	CoachHttpError,
	CoachNetworkError,
	CoachTimeoutError,
	CoachValidationError,
	isTransient,
	type CoachError
} from './errors.js';

export type Method = 'GET' | 'HEAD' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';

export type StreamInit = {
	/** Forwarded as-is (e.g. `range`, `if-none-match`, `x-media-kind`). */
	readonly headers?: Headers;
	readonly body?: ReadableStream<Uint8Array> | Blob;
};

/** A whole answer: its status and JSON body (null when empty or not JSON). */
export type Exchange = { readonly status: number; readonly body: unknown };

export type ExchangeInit = {
	readonly body?: unknown;
	/** Extra headers, e.g. `idempotency-key` and `if-match` for Money's budget writes. */
	readonly headers?: Readonly<Record<string, string>>;
};

export type CoachApiShape = {
	/** GET and decode. */
	readonly get: <A, I>(path: string, contract: Schema.Codec<A, I>) => Effect.Effect<A, CoachError>;
	/** A write whose 2xx body is decoded. */
	readonly send: <A, I>(
		method: Method,
		path: string,
		body: unknown,
		contract: Schema.Codec<A, I>
	) => Effect.Effect<A, CoachError>;
	/** A write whose 2xx body is ignored (204s, or bodies nobody reads). */
	readonly exec: (method: Method, path: string, body?: unknown) => Effect.Effect<void, CoachError>;
	/**
	 * Any status as a value, for APIs whose non-2xx bodies are answers to show (Money's
	 * `{status: "notConnected", message}`, a write's `{outcome: "rejected", error}`). Only the
	 * network and the timeout fail. GETs are retried on network errors; writes never are (the
	 * caller's Idempotency-Key makes its own retry safe).
	 */
	readonly exchange: (
		method: Method,
		path: string,
		init?: ExchangeInit
	) => Effect.Effect<Exchange, CoachNetworkError | CoachTimeoutError>;
	/** A binary relay: the API's response as-is, whatever its status. */
	readonly stream: (
		method: Method,
		path: string,
		init?: StreamInit
	) => Effect.Effect<Response, CoachNetworkError>;
};

export class CoachApi extends Context.Service<CoachApi, CoachApiShape>()(
	'personal-coach/CoachApi'
) {}

/** Writes are retried only when the server can recognise a repeat by its `requestId`. */
const idempotent = (method: Method, body: unknown) =>
	method === 'GET' ||
	method === 'HEAD' ||
	(typeof body === 'object' &&
		body !== null &&
		typeof (body as { requestId?: unknown }).requestId === 'string');

const text = (value: unknown) => (typeof value === 'string' && value.trim() ? value.trim() : null);

/** Reads `{message, code?, errors?: [{field, message}], expectedRevision?, actualRevision?}`. */
function errorBody(raw: string) {
	try {
		const body: unknown = JSON.parse(raw);
		if (body && typeof body === 'object') return body as Record<string, unknown>;
	} catch {
		// Plain text bodies are messages.
	}
	return { message: raw };
}

/** coach-server words its own 401 for a device. Here it means the web app's token is wrong. */
const refusedWebApp =
	"The coach server doesn't recognise this web app. Set the same COACH_INTERNAL_TOKEN for both, then restart both.";

function toError(method: Method, path: string, status: number, raw: string): CoachError {
	const body = errorBody(raw);
	const said = text(body.message) ?? text(raw);
	// The web framework's own refusal: about a field's type, not for the owner.
	const message =
		!said || /^Failed to (deserialize|parse)/.test(said)
			? "The coach couldn't read that. Reload and try again."
			: said;
	if (status === 422) {
		const fields: Record<string, string> = {};
		if (Array.isArray(body.errors))
			for (const item of body.errors)
				if (item && typeof item === 'object') {
					const field = text((item as { field?: unknown }).field) ?? 'form';
					const said = text((item as { message?: unknown }).message);
					if (said) fields[field] ??= said;
				}
		const code = text(body.code) ?? text(body.reason);
		return new CoachValidationError({ message, fields, ...(code ? { code } : {}) });
	}
	if (status === 409) {
		const revision = (key: string) =>
			typeof body[key] === 'number' ? (body[key] as number) : null;
		return new CoachConflictError({
			message,
			expectedRevision: revision('expectedRevision'),
			actualRevision: revision('actualRevision'),
			details: body
		});
	}
	const code = text(body.code);
	return new CoachHttpError({
		method,
		path,
		status,
		code,
		message: status === 401 && code === 'unauthorized' ? refusedWebApp : message
	});
}

export const make = Effect.gen(function* () {
	const config = yield* CoachConfig;
	const client = yield* HttpClient.HttpClient;
	const zone = yield* CallZone;

	const request = (method: Method, path: string) => {
		let built = HttpClientRequest.make(method)(new URL(path, config.apiUrl).href).pipe(
			HttpClientRequest.setHeader('x-request-id', crypto.randomUUID())
		);
		if (zone) built = HttpClientRequest.setHeader(built, 'x-coach-zone', zone);
		if (Option.isSome(config.internalToken))
			built = HttpClientRequest.setHeader(
				built,
				'x-coach-internal-token',
				Redacted.value(config.internalToken.value)
			);
		return built;
	};

	const execute = (method: Method, path: string, built: HttpClientRequest.HttpClientRequest) =>
		client
			.execute(built)
			.pipe(
				Effect.mapError((error) => new CoachNetworkError({ method, path, message: error.message }))
			);

	const call = (
		method: Method,
		path: string,
		body: unknown
	): Effect.Effect<HttpClientResponse.HttpClientResponse, CoachError> => {
		const attempt = Effect.gen(function* () {
			let built = HttpClientRequest.acceptJson(request(method, path));
			if (body !== undefined) built = HttpClientRequest.bodyJsonUnsafe(built, body);
			const response = yield* execute(method, path, built);
			if (response.status >= 200 && response.status < 300) return response;
			const raw = yield* response.text.pipe(Effect.orElseSucceed(() => ''));
			return yield* Effect.fail(toError(method, path, response.status, raw));
		});
		const retried = idempotent(method, body)
			? attempt.pipe(
					Effect.retry({
						schedule: Schedule.exponential(config.backoff).pipe(Schedule.jittered),
						times: config.retries,
						while: isTransient
					})
				)
			: attempt;
		return retried.pipe(
			Effect.timeoutOrElse({
				duration: config.timeout,
				orElse: () => Effect.fail(new CoachTimeoutError({ method, path }))
			})
		);
	};

	const decode = <A, I>(
		method: Method,
		path: string,
		response: HttpClientResponse.HttpClientResponse,
		contract: Schema.Codec<A, I>
	) =>
		response.json.pipe(
			Effect.flatMap(Schema.decodeUnknownEffect(contract)),
			Effect.mapError((error) => new CoachDecodeError({ method, path, message: error.message }))
		);

	const stream = (method: Method, path: string, init: StreamInit = {}) => {
		let built = request(method, path);
		for (const [name, value] of init.headers ?? [])
			built = HttpClientRequest.setHeader(built, name, value);
		const body = init.body;
		if (body !== undefined) {
			const source = body instanceof Blob ? () => body.stream() : () => body;
			built = HttpClientRequest.bodyStream(
				built,
				Stream.fromReadableStream({ evaluate: source, onError: (cause) => cause }),
				{ contentType: init.headers?.get('content-type') ?? undefined }
			);
		}
		const sent = execute(method, path, built).pipe(
			// The fetch client keeps the original web Response; any other client's is rebuilt.
			Effect.map((response) =>
				Option.getOrElse(
					HttpClientResponse.toWeb(response),
					() =>
						new Response(Stream.toReadableStream(response.stream), {
							status: response.status,
							headers: new Headers(response.headers)
						})
				)
			)
		);
		// A streamed body can't be replayed; a GET can.
		return method === 'GET' || method === 'HEAD'
			? sent.pipe(
					Effect.retry({
						schedule: Schedule.exponential(config.backoff).pipe(Schedule.jittered),
						times: config.retries
					})
				)
			: sent;
	};

	const exchange = (method: Method, path: string, init: ExchangeInit = {}) => {
		const attempt = Effect.gen(function* () {
			let built = HttpClientRequest.acceptJson(request(method, path));
			for (const [name, value] of Object.entries(init.headers ?? {}))
				built = HttpClientRequest.setHeader(built, name, value);
			if (init.body !== undefined) built = HttpClientRequest.bodyJsonUnsafe(built, init.body);
			const response = yield* execute(method, path, built);
			const raw = yield* response.text.pipe(Effect.orElseSucceed(() => ''));
			let body: unknown = null;
			try {
				body = raw ? JSON.parse(raw) : null;
			} catch {
				body = null;
			}
			return { status: response.status, body } satisfies Exchange;
		});
		const retried =
			method === 'GET'
				? attempt.pipe(
						Effect.retry({
							schedule: Schedule.exponential(config.backoff).pipe(Schedule.jittered),
							times: config.retries
						})
					)
				: attempt;
		return retried.pipe(
			Effect.timeoutOrElse({
				duration: config.timeout,
				orElse: () => Effect.fail(new CoachTimeoutError({ method, path }))
			})
		);
	};

	return CoachApi.of({
		exchange,
		get: (path, contract) =>
			Effect.flatMap(call('GET', path, undefined), (response) =>
				decode('GET', path, response, contract)
			),
		send: (method, path, body, contract) =>
			Effect.flatMap(call(method, path, body), (response) =>
				decode(method, path, response, contract)
			),
		exec: (method, path, body) => Effect.asVoid(call(method, path, body)),
		stream
	});
});

/** Needs an `HttpClient` and `CoachConfig`. */
export const layer = Layer.effect(CoachApi, make);

// Accessors, so domain modules read as `get('/v1/goals', Goal)`.

export const get = <A, I>(path: string, contract: Schema.Codec<A, I>) =>
	Effect.gen(function* () {
		return yield* (yield* CoachApi).get(path, contract);
	});

export const send = <A, I>(
	method: Method,
	path: string,
	body: unknown,
	contract: Schema.Codec<A, I>
) =>
	Effect.gen(function* () {
		return yield* (yield* CoachApi).send(method, path, body, contract);
	});

export const exec = (method: Method, path: string, body?: unknown) =>
	Effect.gen(function* () {
		return yield* (yield* CoachApi).exec(method, path, body);
	});

export const exchange = (method: Method, path: string, init?: ExchangeInit) =>
	Effect.gen(function* () {
		return yield* (yield* CoachApi).exchange(method, path, init);
	});

export const stream = (method: Method, path: string, init?: StreamInit) =>
	Effect.gen(function* () {
		return yield* (yield* CoachApi).stream(method, path, init);
	});

/** Encodes one path segment (ids from URLs). */
export const segment = (value: string) => encodeURIComponent(value);
