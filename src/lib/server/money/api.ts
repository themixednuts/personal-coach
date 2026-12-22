/**
 * Money over ynab-rs through coach-server (`/v1/money/*`). coach-server holds the tokens and the
 * outbox; this module only speaks its contract:
 * - reads give `Live` data, `Unavailable` (one of the not-connected states: no figures at all)
 *   or `Refused` (ynab-rs's own 404/422, or a request the proxy turned down);
 * - writes give the outbox's outcome: applied, rejected (keep the form, explain), review,
 *   waitingToSync (not in any balance), or one of the above.
 * Every call goes through `CoachApi.exchange`, so non-2xx answers are values, not failures.
 */
import { Effect, Schema } from 'effect';
import { CoachDecodeError, CoachHttpError } from '../effect/errors.js';
import { exchange, segment, type Exchange, type Method } from '../effect/http.js';
import {
	AuthorizeStart,
	BudgetError,
	Groceries,
	MoneyStatus,
	NotConnected,
	Outbox,
	OutboxItem,
	PriceIds,
	unavailableStates,
	type UnavailableState
} from './contracts.js';

export type Unavailable = {
	readonly kind: 'unavailable';
	readonly status: UnavailableState;
	readonly message: string;
	readonly retryAfterSeconds: number | null;
	readonly checkedAt: string | null;
};

export type Refused = {
	readonly kind: 'refused';
	readonly httpStatus: number;
	readonly code: string;
	readonly message: string;
	/** ynab-rs's `details.reason` (revision_changed, bank_import_matched, ...), when sent. */
	readonly reason: string | null;
};

export type Live<A> = {
	readonly kind: 'live';
	readonly data: A;
	readonly revision: number | null;
	readonly fetchedAt: string | null;
	readonly source: string | null;
};

export type Read<A> = Live<A> | Unavailable | Refused;

export type WriteResult =
	| { readonly kind: 'applied'; readonly data: unknown; readonly change: OutboxItem | null }
	| {
			readonly kind: 'waitingToSync';
			readonly status: string;
			readonly message: string;
			readonly change: OutboxItem | null;
	  }
	| { readonly kind: 'needsDetails'; readonly change: OutboxItem | null }
	| {
			readonly kind: 'rejected' | 'review';
			readonly httpStatus: number;
			readonly code: string;
			readonly message: string;
			readonly reason: string | null;
			readonly change: OutboxItem | null;
	  }
	| Unavailable
	| Refused;

const record = (value: unknown): Record<string, unknown> =>
	value && typeof value === 'object' && !Array.isArray(value)
		? (value as Record<string, unknown>)
		: {};
const str = (value: unknown) => (typeof value === 'string' && value ? value : null);

const notConnected = Schema.decodeUnknownOption(NotConnected);
const budgetError = Schema.decodeUnknownOption(BudgetError);
const outboxItem = Schema.decodeUnknownOption(OutboxItem);

/** A not-connected body, or null. */
export function unavailableOf(body: unknown): Unavailable | null {
	const found = notConnected(body);
	if (found._tag === 'None') return null;
	const value = found.value;
	return {
		kind: 'unavailable',
		status: value.status,
		message: value.message,
		retryAfterSeconds: value.retryAfterSeconds ?? null,
		checkedAt: value.checkedAt ?? null
	};
}

/** ynab-rs's `{error}` or coach-server's `{code, message}`, as a refusal. */
function refusedOf(httpStatus: number, body: unknown): Refused | null {
	const outer = record(body);
	const error = budgetError(outer.error ?? body);
	if (error._tag === 'Some') {
		const details = record(error.value.details);
		return {
			kind: 'refused',
			httpStatus,
			code: error.value.code,
			message: error.value.message,
			reason: str(details.reason)
		};
	}
	const message = str(outer.message);
	return message
		? {
				kind: 'refused',
				httpStatus,
				code: str(outer.code) ?? `http${httpStatus}`,
				message,
				reason: null
			}
		: null;
}

const unexpected = (method: Method, path: string, answer: Exchange) =>
	new CoachHttpError({
		method,
		path,
		status: answer.status,
		code: str(record(answer.body).code),
		message: str(record(answer.body).message) ?? `The coach service answered ${answer.status}.`
	});

const decode = <A, I>(method: Method, path: string, contract: Schema.Codec<A, I>, value: unknown) =>
	Schema.decodeUnknownEffect(contract)(value).pipe(
		Effect.mapError((error) => new CoachDecodeError({ method, path, message: error.message }))
	);

/** Reads `/v1/money/budget/{path}` (the chosen budget). `path` is already percent-encoded. */
export const budgetRead = <A, I>(path: string, contract: Schema.Codec<A, I>, refresh = false) => {
	const url = `/v1/money/budget/${path}${refresh ? `${path.includes('?') ? '&' : '?'}refresh=1` : ''}`;
	return readEnvelope('GET', url, contract);
};

/** `POST months/{m}/auto-assign/preview`: a read sent as a POST (never queued). */
export const autoAssignPreview = <A, I>(
	month: string,
	strategy: string,
	contract: Schema.Codec<A, I>
) =>
	readEnvelope('POST', `/v1/money/budget/months/${segment(month)}/auto-assign/preview`, contract, {
		strategy
	});

function readEnvelope<A, I>(
	method: Method,
	url: string,
	contract: Schema.Codec<A, I>,
	body?: unknown
) {
	return Effect.gen(function* () {
		const answer = yield* exchange(method, url, body === undefined ? {} : { body });
		const outer = record(answer.body);
		if (
			answer.status >= 200 &&
			answer.status < 300 &&
			outer.status === 'connected' &&
			'data' in outer
		) {
			const data = yield* decode(method, url, contract, outer.data);
			return {
				kind: 'live',
				data,
				revision: typeof outer.revision === 'number' ? outer.revision : null,
				fetchedAt: str(outer.fetchedAt),
				source: str(outer.source)
			} satisfies Live<A> as Read<A>;
		}
		const gone = unavailableOf(answer.body);
		if (gone) return gone as Read<A>;
		if (answer.status >= 400 && answer.status < 500) {
			const refused = refusedOf(answer.status, answer.body);
			if (refused) return refused as Read<A>;
		}
		return yield* Effect.fail(unexpected(method, url, answer));
	});
}

export type WriteInit = {
	/** The form's requestId: the Idempotency-Key, so a double submit or a replay applies once. */
	readonly requestId: string;
	/** The revision the form was prepared against (`If-Match: "rev-<n>"`); null for creates. */
	readonly revision?: number | null;
	readonly body?: unknown;
};

/** A budget write through the outbox. `path` is below the budget and already encoded. */
export const budgetWrite = (method: Method, path: string, init: WriteInit) =>
	writeAnswer(method, `/v1/money/budget/${path}`, {
		headers: {
			'idempotency-key': init.requestId,
			...(init.revision != null ? { 'if-match': `"rev-${init.revision}"` } : {})
		},
		...(init.body === undefined ? {} : { body: init.body })
	});

function writeAnswer(
	method: Method,
	url: string,
	init: { headers?: Record<string, string>; body?: unknown }
) {
	return Effect.gen(function* () {
		const answer = yield* exchange(method, url, init);
		const outer = record(answer.body);
		const change = outboxItem(outer.change);
		const changed = change._tag === 'Some' ? change.value : null;
		switch (outer.outcome) {
			case 'applied':
				return { kind: 'applied', data: outer.data ?? null, change: changed } as WriteResult;
			case 'waitingToSync':
				return {
					kind: 'waitingToSync',
					status: str(outer.status) ?? 'unreachable',
					message:
						str(outer.message) ??
						"Saved here, waiting to sync. It isn't in your budget or balances yet.",
					change: changed
				} as WriteResult;
			case 'needsDetails':
				return { kind: 'needsDetails', change: changed } as WriteResult;
			case 'rejected':
			case 'review': {
				const refused = refusedOf(answer.status, answer.body);
				return {
					kind: outer.outcome,
					httpStatus: answer.status,
					code: refused?.code ?? `http${answer.status}`,
					message: refused?.message ?? 'Your budget refused this change.',
					reason: refused?.reason ?? null,
					change: changed
				} as WriteResult;
			}
		}
		const gone = unavailableOf(answer.body);
		if (gone) return gone as WriteResult;
		if (answer.status >= 400 && answer.status < 500) {
			const refused = refusedOf(answer.status, answer.body);
			if (refused) return refused as WriteResult;
		}
		return yield* Effect.fail(unexpected(method, url, answer));
	});
}

// ---- Connection ----

/** Always 200. `refresh` skips coach-server's 30 s cache of ynab-rs's budget list. */
export const moneyStatus = (refresh = false) =>
	Effect.gen(function* () {
		const path = `/v1/money/status${refresh ? '?refresh=1' : ''}`;
		const answer = yield* exchange('GET', path);
		if (answer.status !== 200) return yield* Effect.fail(unexpected('GET', path, answer));
		return yield* decode('GET', path, MoneyStatus, answer.body);
	});

export type ConnectStart =
	| { readonly kind: 'redirect'; readonly authorizeUrl: string }
	| { readonly kind: 'refused'; readonly code: string; readonly message: string };

/** Starts a sign-in with the budget: the browser goes to `authorizeUrl`. */
export const startConnection = (redirectUri: string) =>
	Effect.gen(function* () {
		const path = '/v1/money/connection/start';
		const answer = yield* exchange('POST', path, { body: { redirectUri, allowChanges: true } });
		if (answer.status === 200) {
			const { authorizeUrl } = yield* decode('POST', path, AuthorizeStart, answer.body);
			return { kind: 'redirect', authorizeUrl } as ConnectStart;
		}
		const refused = refusedOf(answer.status, answer.body);
		if (refused)
			return { kind: 'refused', code: refused.code, message: refused.message } as ConnectStart;
		return yield* Effect.fail(unexpected('POST', path, answer));
	});

export type StatusOrRefused =
	| { readonly kind: 'status'; readonly status: MoneyStatus }
	| { readonly kind: 'refused'; readonly code: string; readonly message: string };

function statusAnswer(method: Method, path: string, body?: unknown) {
	return Effect.gen(function* () {
		const answer = yield* exchange(method, path, body === undefined ? {} : { body });
		if (answer.status === 200) {
			const status = yield* decode(method, path, MoneyStatus, answer.body);
			return { kind: 'status', status } as StatusOrRefused;
		}
		const refused = refusedOf(answer.status, answer.body);
		if (refused)
			return { kind: 'refused', code: refused.code, message: refused.message } as StatusOrRefused;
		return yield* Effect.fail(unexpected(method, path, answer));
	});
}

/** Finishes the sign-in with the callback's `code` and `state`. */
export const finishConnection = (code: string, state: string) =>
	statusAnswer('POST', '/v1/money/connection/callback', { code, state });

/** Chooses the budget and/or the grocery categories. */
export const updateConnection = (input: { budgetId?: string; groceryCategoryIds?: string[] }) =>
	statusAnswer('PUT', '/v1/money/connection', input);

/** Forgets the tokens here (waiting writes stay). */
export const disconnect = Effect.gen(function* () {
	const path = '/v1/money/connection';
	const answer = yield* exchange('DELETE', path);
	if (answer.status !== 204 && answer.status !== 200)
		return yield* Effect.fail(unexpected('DELETE', path, answer));
});

// ---- Outbox ----

export const readOutbox = (includeDiscarded = false) =>
	Effect.gen(function* () {
		const path = `/v1/money/outbox${includeDiscarded ? '?includeDiscarded=true' : ''}`;
		const answer = yield* exchange('GET', path);
		if (answer.status !== 200) return yield* Effect.fail(unexpected('GET', path, answer));
		return yield* decode('GET', path, Outbox, answer.body);
	});

/** Retry now: replays waiting writes in order and returns the list. */
export const syncOutbox = Effect.gen(function* () {
	const path = '/v1/money/outbox/sync';
	const answer = yield* exchange('POST', path);
	if (answer.status !== 200) return yield* Effect.fail(unexpected('POST', path, answer));
	return yield* decode('POST', path, Outbox, answer.body);
});

/** 204, or a refusal (`alreadyApplied` 409, unknown 404). */
const outboxCall = (method: Method, path: string) =>
	Effect.gen(function* () {
		const answer = yield* exchange(method, path);
		if (answer.status === 204 || answer.status === 200) return null;
		const refused = refusedOf(answer.status, answer.body);
		if (refused) return refused;
		return yield* Effect.fail(unexpected(method, path, answer));
	});

export const discardChange = (id: string) =>
	outboxCall('DELETE', `/v1/money/outbox/${segment(id)}`);
export const restoreChange = (id: string) =>
	outboxCall('POST', `/v1/money/outbox/${segment(id)}/restore`);

/** A cash expense, kept until the owner picks its account, payee and category. */
export const addCash = (input: {
	requestId: string;
	amountCents: number;
	memo?: string;
	spentOn?: string;
}) => writeAnswer('POST', '/v1/money/cash', { body: input });

export type CashDetails = {
	accountId: string;
	payee: string;
	categoryKind: 'category' | 'ready-to-assign';
	categoryId?: string;
};

/** Sends a cash entry to the budget (or keeps it waiting to sync). */
export const completeCash = (id: string, details: CashDetails) =>
	writeAnswer('PUT', `/v1/money/outbox/${segment(id)}/details`, { body: details });

// ---- Grocery prices ----

export const readGroceries = Effect.gen(function* () {
	const path = '/v1/money/groceries';
	const answer = yield* exchange('GET', path);
	if (answer.status === 200)
		return {
			kind: 'live',
			data: yield* decode('GET', path, Groceries, answer.body),
			revision: null,
			fetchedAt: null,
			source: null
		} as Read<Groceries>;
	const gone = unavailableOf(answer.body);
	if (gone) return gone as Read<Groceries>;
	const refused = refusedOf(answer.status, answer.body);
	if (refused) return refused as Read<Groceries>;
	return yield* Effect.fail(unexpected('GET', path, answer));
});

export type PriceLine = { name: string; cents: number; amount: number; unit: string };

export const logGroceryPrices = (
	transactionId: string,
	input: { requestId: string; date: string; items: PriceLine[] }
) =>
	Effect.gen(function* () {
		const path = `/v1/money/groceries/${segment(transactionId)}/prices`;
		const answer = yield* exchange('POST', path, { body: input });
		if (answer.status === 200 || answer.status === 201) {
			const { priceIds } = yield* decode('POST', path, PriceIds, answer.body);
			return { kind: 'saved', priceIds } as const;
		}
		const gone = unavailableOf(answer.body);
		if (gone) return gone;
		const refused = refusedOf(answer.status, answer.body);
		if (refused) return refused;
		return yield* Effect.fail(unexpected('POST', path, answer));
	});

export const skipGrocery = (transactionId: string, skip: boolean) =>
	outboxCall(skip ? 'PUT' : 'DELETE', `/v1/money/groceries/${segment(transactionId)}/skip`);

export const isUnavailableState = (value: unknown): value is UnavailableState =>
	(unavailableStates as readonly unknown[]).includes(value);
