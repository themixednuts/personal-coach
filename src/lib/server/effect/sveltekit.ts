/**
 * The SvelteKit boundary (tech design §4.2). Load functions, form actions and endpoints build
 * an Effect program and run it here, at the outermost edge:
 * - the program gets a `CoachApi` on the plain `fetch` and the request's abort signal. Not
 *   `event.fetch`: that adds the page's `Origin` and cookies, and coach-server takes an `Origin`
 *   to mean a browser is calling and refuses it when no internal token is set;
 * - typed failures become SvelteKit outcomes here, outside `Effect.gen`, so `error()`,
 *   `redirect()` and `fail()` are never caught as defects inside a program.
 */
import { COACH_API_URL, COACH_INTERNAL_TOKEN } from '$app/env/private';
import {
	error,
	fail,
	isActionFailure,
	redirect,
	type ActionFailure,
	type RequestEvent
} from '@sveltejs/kit';
import { Cause, ConfigProvider, Effect, Exit, Layer, Option } from 'effect';
import { FetchHttpClient } from 'effect/http';
import { requestZone } from '../zone.js';
import { CallZone, layerFromConfig } from './config.js';
import { isNotFound, isUnavailable, type CoachError } from './errors.js';
import { CoachApi, layer as coachApiLayer } from './http.js';

type Event = Pick<RequestEvent, 'request'>;

/** `CoachApi` with this deployment's config. */
export function coachLayer() {
	const env: Record<string, string> = { COACH_API_URL };
	if (COACH_INTERNAL_TOKEN) env.COACH_INTERNAL_TOKEN = COACH_INTERNAL_TOKEN;
	// A bad COACH_API_URL is a deployment defect, not a request failure.
	const config = layerFromConfig.pipe(
		Layer.provide(ConfigProvider.layer(ConfigProvider.fromUnknown(env))),
		Layer.orDie
	);
	const zone = Layer.succeed(CallZone, requestZone());
	return coachApiLayer.pipe(Layer.provide(Layer.mergeAll(config, zone, FetchHttpClient.layer)));
}

const run = <A, E>(event: Event, program: Effect.Effect<A, E, CoachApi>) =>
	Effect.runPromiseExit(program.pipe(Effect.provide(coachLayer())), {
		signal: event.request.signal
	});

/** Runs a program whose answer can be done without: null when it fails. */
export async function runQuietly<A>(event: Event, program: Effect.Effect<A, CoachError, CoachApi>) {
	const exit = await run(event, program);
	return Exit.isSuccess(exit) ? exit.value : null;
}

/** The typed failure, or the cause rethrown as-is (defects, interruption). */
function failure<E>(cause: Cause.Cause<E>): E {
	const found = Cause.findErrorOption(cause);
	if (Option.isSome(found)) return found.value;
	throw Cause.squash(cause);
}

const drift = (e: CoachError) => {
	if (e._tag === 'CoachDecodeError')
		console.error(`[coach] contract mismatch on ${e.method} ${e.path}: ${e.message}`);
};

export type LoadMessages = { notFound?: string; unavailable?: string };

/**
 * Runs a load program. Not found → 404; unreachable, slow or 5xx → 503; a contract mismatch →
 * 502 (logged, never shown as an empty screen); other rejections keep their status.
 */
export async function runLoad<A>(
	event: Event,
	program: Effect.Effect<A, CoachError, CoachApi>,
	messages: LoadMessages = {}
): Promise<A> {
	const exit = await run(event, program);
	if (Exit.isSuccess(exit)) return exit.value;
	const e = failure(exit.cause);
	drift(e);
	if (isNotFound(e)) error(404, messages.notFound ?? 'Not found.');
	if (isUnavailable(e))
		error(503, messages.unavailable ?? 'The coach service is unavailable. Reload to try again.');
	if (e._tag === 'CoachDecodeError')
		error(502, "The coach service sent data this app doesn't understand. Reload after updating.");
	if (e._tag === 'CoachHttpError') error(e.status, e.message);
	error(502, e.message);
}

export type ActionProblem = {
	/** 422, 409, another 4xx as sent (403, 404…), 502 for a contract mismatch, else 503. */
	status: number;
	message: string;
	fields: Record<string, string>;
	/** The typed failure, for routes that word a specific case (e.g. an import's 502). */
	error: CoachError;
};

type DefaultFailure = { message: string; errors: Record<string, string> };

export type ActionOptions<A, F> = {
	/** Shapes `fail(status, …)`'s data (default `{ message, errors }`). */
	failure?: (problem: ActionProblem) => F;
	/** Message for unreachable / slow / 5xx. */
	unavailable?: string;
	/** Plain (no-JS) posts go here after success (PRG). Enhanced posts get the value back. */
	redirectTo?: (value: A) => string | null;
	/** Redirect enhanced posts too (the page moves on, e.g. to a new recipe). */
	redirectEnhanced?: boolean;
};

const enhanced = (request: Request) => request.headers.has('x-sveltekit-action');

/**
 * Runs a form action program: 422 / 409 / 404 / 503 become `fail()` with the message and field
 * errors; success redirects plain posts (PRG) when `redirectTo` says where.
 */
export async function runAction<A, F extends Record<string, unknown> = DefaultFailure>(
	event: Event,
	program: Effect.Effect<A, CoachError, CoachApi>,
	options: ActionOptions<A, F> = {}
): Promise<A | ActionFailure<F>> {
	const exit = await run(event, program);
	if (Exit.isSuccess(exit)) {
		const target = options.redirectTo?.(exit.value) ?? null;
		if (target && (options.redirectEnhanced || !enhanced(event.request))) redirect(303, target);
		return exit.value;
	}
	const e = failure(exit.cause);
	drift(e);
	const problem: ActionProblem =
		e._tag === 'CoachValidationError'
			? { status: 422, message: e.message, fields: e.fields, error: e }
			: e._tag === 'CoachConflictError'
				? { status: 409, message: e.message, fields: {}, error: e }
				: e._tag === 'CoachHttpError' && e.status >= 400 && e.status < 500
					? { status: e.status, message: e.message, fields: {}, error: e }
					: e._tag === 'CoachDecodeError'
						? {
								status: 502,
								message: 'The coach service sent an unexpected answer. Reload to check.',
								fields: {},
								error: e
							}
						: {
								status: 503,
								message: options.unavailable ?? "Couldn't save. Try again.",
								fields: {},
								error: e
							};
	const data =
		options.failure?.(problem) ??
		({ message: problem.message, errors: problem.fields } as DefaultFailure as unknown as F);
	return fail(problem.status, data);
}

export { isActionFailure };

/**
 * Runs an endpoint (`+server.ts`) program that builds its own `Response`. Failures become a
 * plain-text response with the matching status.
 */
export async function runEndpoint(
	event: Event,
	program: Effect.Effect<Response, CoachError, CoachApi>
): Promise<Response> {
	const exit = await run(event, program);
	if (Exit.isSuccess(exit)) return exit.value;
	const e = failure(exit.cause);
	drift(e);
	const status =
		e._tag === 'CoachValidationError'
			? 422
			: e._tag === 'CoachConflictError'
				? 409
				: e._tag === 'CoachHttpError' && e.status < 500
					? e.status
					: e._tag === 'CoachDecodeError'
						? 502
						: 503;
	const message = isUnavailable(e)
		? "Couldn't reach the coach service. Try again."
		: e._tag === 'CoachTimeoutError'
			? 'Timed out.'
			: e.message;
	return new Response(message, {
		status,
		headers: { 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'private, no-store' }
	});
}

export { decodeForm, formRecord } from './form.js';
