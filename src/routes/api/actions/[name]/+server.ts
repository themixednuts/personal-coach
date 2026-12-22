import { json } from '@sveltejs/kit';
import { Effect } from 'effect';
import { invokeAction, type Context } from '#lib/actions/handlers.server.js';
import type { CoachError } from '#lib/server/effect/errors.js';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import type { RequestHandler } from './$types.js';

/**
 * One action call from this app's own page (the browser invoker: WebMCP today, voice later).
 * Same origin only; the body is `{ input, context?, confirmed? }`. Every answer is JSON an agent
 * can act on: `{ ok: true, … }` or `{ ok: false, code, message, fields?, retryable }`.
 */
const answer = (status: number, body: Record<string, unknown>) =>
	json(body, { status, headers: { 'cache-control': 'private, no-store' } });

function failure(e: CoachError) {
	switch (e._tag) {
		case 'CoachValidationError':
			return answer(422, {
				ok: false,
				code: e.code ?? 'validation_error',
				message: e.message,
				fields: e.fields,
				retryable: false
			});
		case 'CoachConflictError':
			return answer(409, {
				ok: false,
				code: 'version_conflict',
				message: e.message,
				retryable: false
			});
		case 'CoachDecodeError':
			return answer(502, {
				ok: false,
				code: 'contract_mismatch',
				message: "The coach service sent data this app doesn't understand.",
				retryable: false
			});
		case 'CoachNetworkError':
		case 'CoachTimeoutError':
			return answer(503, {
				ok: false,
				code: 'unreachable',
				message: "Couldn't reach the coach service.",
				retryable: true
			});
		case 'CoachHttpError':
			return answer(e.status, {
				ok: false,
				code:
					e.status === 404
						? 'not_found'
						: e.status === 403
							? 'forbidden'
							: e.status >= 500
								? 'unreachable'
								: 'rejected',
				message: e.message,
				retryable: e.status >= 500
			});
	}
}

const text = (value: unknown, max = 120) =>
	typeof value === 'string' && value.length <= max ? value : undefined;

export const POST: RequestHandler = async (event) => {
	const { request, url, params } = event;
	// JSON posts skip SvelteKit's form CSRF check, so require this origin explicitly.
	const origin = request.headers.get('origin');
	const site = request.headers.get('sec-fetch-site');
	if ((origin && origin !== url.origin) || (site && site !== 'same-origin'))
		return answer(403, {
			ok: false,
			code: 'forbidden',
			message: 'Same-origin only.',
			retryable: false
		});
	const body = (await request.json().catch(() => null)) as {
		input?: unknown;
		context?: { recipeId?: unknown; leadId?: unknown };
		confirmed?: unknown;
	} | null;
	if (!body || typeof body !== 'object')
		return answer(400, {
			ok: false,
			code: 'validation_error',
			message: 'Send { input }.',
			retryable: false
		});
	// Only the screen's own ids; a capture source is set by server-side surfaces, never posted.
	const context: Context = {};
	const recipeId = text(body.context?.recipeId);
	const leadId = text(body.context?.leadId);
	if (recipeId) context.recipeId = recipeId;
	if (leadId) context.leadId = leadId;
	return runEndpoint(
		event,
		invokeAction(params.name, body.input, { context, confirmed: body.confirmed === true }).pipe(
			Effect.map((result) => answer(200, result)),
			Effect.catch((e: CoachError) => Effect.succeed(failure(e)))
		)
	);
};
