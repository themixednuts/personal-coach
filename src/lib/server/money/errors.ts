/**
 * A Money answer that isn't a success, as the typed error the action layer and forms already
 * handle, keeping the server's own message (never a generic one):
 * - 422 → validation; 409 (rejected, review, conflicts) → conflict; else an HTTP error with
 *   the not-connected state's status (409 / 401 / 403 / 503).
 */
import { CoachConflictError, CoachHttpError, CoachValidationError } from '../effect/errors.js';
import type { Refused, Unavailable, WriteResult } from './api.js';

const unavailableStatus = {
	notConnected: 409,
	budgetNotChosen: 409,
	reauthRequired: 401,
	scopeInsufficient: 403,
	maintenance: 503,
	unreachable: 503
} as const;

type Failure = Refused | Unavailable | Extract<WriteResult, { kind: 'rejected' | 'review' }>;

export function moneyError(result: Failure | WriteResult) {
	if (result.kind === 'unavailable')
		return new CoachHttpError({
			method: 'MONEY',
			path: '/v1/money',
			status: unavailableStatus[result.status],
			code: result.status,
			message: result.message
		});
	if (result.kind === 'refused' || result.kind === 'rejected' || result.kind === 'review') {
		if (result.httpStatus === 422)
			return new CoachValidationError({ message: result.message, fields: {}, code: result.code });
		if (result.httpStatus === 409 || result.kind !== 'refused')
			return new CoachConflictError({
				message: result.message,
				expectedRevision: null,
				actualRevision: null,
				details: { code: result.code, reason: result.reason }
			});
		return new CoachHttpError({
			method: 'MONEY',
			path: '/v1/money',
			status: result.httpStatus,
			code: result.code,
			message: result.message
		});
	}
	return new CoachHttpError({
		method: 'MONEY',
		path: '/v1/money',
		status: 502,
		code: null,
		message: 'The budget sent an unexpected answer.'
	});
}
