/**
 * Money's form actions: each budget write is one form post through the outbox
 * (`budgetWrite`). What the owner sees:
 * - applied → done (toast; plain posts redirect back, PRG);
 * - waitingToSync → done, saying it waits and isn't in any balance;
 * - rejected / review / refused → the form stays with ynab-rs's own message (`fail`), and the
 *   page reloads with a fresh revision and requestId;
 * - not connected (any state) → the state's message, never a figure.
 */
import {
	fail,
	isActionFailure,
	redirect,
	type ActionFailure,
	type RequestEvent
} from '@sveltejs/kit';
import { Effect } from 'effect';
import type { CoachError } from '../effect/errors.js';
import type { CoachApi } from '../effect/http.js';
import { runAction } from '../effect/sveltekit.js';
import { toMilliunits } from '#lib/money.js';
import type { WriteResult } from './api.js';

export type FormFailure = { form: string; message: string; reason?: string | null };
export type FormDone = { form: string; ok: true; message: string; waiting: boolean };

const enhanced = (request: Request) => request.headers.has('x-sveltekit-action');

/** `isActionFailure`, narrowing a typed failure out of a union. */
export const failed = <A, F>(value: A | ActionFailure<F>): value is ActionFailure<F> =>
	isActionFailure(value);

const statusOf = (result: WriteResult) =>
	result.kind === 'unavailable'
		? result.status === 'maintenance' || result.status === 'unreachable'
			? 503
			: result.status === 'reauthRequired'
				? 401
				: result.status === 'scopeInsufficient'
					? 403
					: 409
		: 'httpStatus' in result
			? result.httpStatus
			: 409;

/** Runs one write and turns its outcome into the page's answer. */
export async function writeForm(
	event: Pick<RequestEvent, 'fetch' | 'request'>,
	form: string,
	program: Effect.Effect<WriteResult, CoachError, CoachApi>,
	options: { done: string; back: string }
) {
	const result = await runAction(event, program, {
		failure: (problem): FormFailure => ({ form, message: problem.message }),
		unavailable: "Couldn't reach your coach server. Try again."
	});
	if (failed(result)) return result;
	if (
		result.kind === 'applied' ||
		result.kind === 'waitingToSync' ||
		result.kind === 'needsDetails'
	) {
		const waiting = result.kind !== 'applied';
		if (!enhanced(event.request)) redirect(303, options.back);
		return {
			form,
			ok: true as const,
			waiting,
			message: result.kind === 'waitingToSync' ? result.message : options.done
		} satisfies FormDone;
	}
	return fail(statusOf(result), {
		form,
		message: result.message,
		reason: 'reason' in result ? result.reason : null
	} satisfies FormFailure);
}

/** A form problem found before anything is sent. */
export const invalid = (form: string, message: string) =>
	fail(422, { form, message } satisfies FormFailure);

export const field = (data: FormData, key: string) => String(data.get(key) ?? '').trim();

/** The form's requestId (the Idempotency-Key); a fresh one when missing or malformed. */
export const keyOf = (data: FormData) => {
	const value = field(data, 'requestId');
	return /^[\x21-\x7e]{8,200}$/.test(value) ? value : crypto.randomUUID();
};

/** The revision the form was prepared against, or null. */
export const revisionOf = (data: FormData, key = 'revision') => {
	const value = Number(field(data, key));
	return Number.isInteger(value) && value >= 0 ? value : null;
};

/** A positive amount typed by the owner, in milliunits; null when it isn't one. */
export const positiveAmount = (data: FormData, key: string) => {
	const value = toMilliunits(field(data, key));
	return value !== null && value > 0 ? value : null;
};

/** A signed amount; `direction` (outflow|inflow) sets the sign when given. */
export const signedAmount = (data: FormData, key: string, directionKey = 'direction') => {
	const value = toMilliunits(field(data, key));
	if (value === null) return null;
	const direction = field(data, directionKey);
	if (direction === 'outflow') return -Math.abs(value);
	if (direction === 'inflow') return Math.abs(value);
	return value;
};

export const isDay = (value: string) => /^\d{4}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])$/.test(value);
export const isMonth = (value: string) => /^\d{4}-(0[1-9]|1[0-2])$/.test(value);

/** Plain posts land back where they came from (same-origin paths only). */
export const backTo = (data: FormData, fallback: string) => {
	const to = field(data, 'back');
	return to.startsWith('/') && !to.startsWith('//') ? to : fallback;
};
