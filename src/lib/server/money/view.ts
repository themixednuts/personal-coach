/**
 * The load side of every Money screen: the connection first, then the screen's reads only when
 * the budget is connected. Anything not connected (or a read that comes back not connected)
 * becomes one `gate` the screen shows instead of figures. Nothing is ever zero-filled.
 */
import { Effect } from 'effect';
import type { CoachError } from '../effect/errors.js';
import type { CoachApi } from '../effect/http.js';
import { moneyStatus, type Read, type Refused } from './api.js';
import type { MoneyStatus, OutboxCounts, UnavailableState } from './contracts.js';

/** Why there are no figures, in the server's words. */
export type Gate = {
	status: UnavailableState;
	message: string;
	configured: boolean;
	retryAfterSeconds: number | null;
	checkedAt: string | null;
};

/** What every Money screen knows about the connection. */
export type Summary = {
	connected: boolean;
	budgetName: string | null;
	currency: string;
	currentMonth: string | null;
	/** The budget's own, which says what day a moment at the bank was. */
	timeZone: string;
	canWrite: boolean;
	outbox: OutboxCounts;
	groceryCategoryIds: string[];
};

const defaultMessage: Record<UnavailableState, string> = {
	notConnected: 'Connect your budget in Settings › Budget.',
	budgetNotChosen: 'Choose a budget in Settings › Budget.',
	reauthRequired: 'Your budget connection expired. Reconnect in Settings › Budget.',
	scopeInsufficient: "Your budget didn't allow this.",
	maintenance: "Your budget isn't taking changes right now. Try again shortly.",
	unreachable: "Can't reach your budget right now."
};

export const summaryOf = (status: MoneyStatus): Summary => ({
	connected: status.status === 'connected',
	budgetName: status.budget?.name ?? null,
	currency: status.budget?.currencyCode ?? 'USD',
	currentMonth: status.budget?.currentMonth ?? null,
	timeZone: status.budget?.timeZone ?? 'UTC',
	canWrite: status.canWrite,
	outbox: status.outbox,
	groceryCategoryIds: [...status.groceryCategoryIds]
});

export const gateOf = (status: MoneyStatus): Gate | null =>
	status.status === 'connected'
		? null
		: {
				status: status.status,
				message: status.message ?? defaultMessage[status.status],
				configured: status.configured,
				retryAfterSeconds: null,
				checkedAt: status.checkedAt ?? null
			};

type Reads = Record<string, Effect.Effect<Read<unknown>, CoachError, CoachApi>>;
type DataOf<R extends Reads> = {
	[K in keyof R]: R[K] extends Effect.Effect<Read<infer A>, CoachError, CoachApi> ? A : never;
};

export type View<D> =
	| { summary: Summary; gate: Gate; refused: null; data: null; revision: null; fetchedAt: null }
	| { summary: Summary; gate: null; refused: Refused; data: null; revision: null; fetchedAt: null }
	| {
			summary: Summary;
			gate: null;
			refused: null;
			data: D;
			revision: number | null;
			fetchedAt: string | null;
	  };

/**
 * Status, then (when connected) the reads together. `revision` is the first read's (the one the
 * screen's writes are prepared against); `fetchedAt` the oldest.
 */
export const withBudget = <R extends Reads>(reads: (summary: Summary) => R, refresh = false) =>
	Effect.gen(function* () {
		const status = yield* moneyStatus(refresh);
		const summary = summaryOf(status);
		const gate = gateOf(status);
		if (gate)
			return { summary, gate, refused: null, data: null, revision: null, fetchedAt: null } as View<
				DataOf<R>
			>;
		const entries = Object.entries(reads(summary));
		const results = yield* Effect.all(
			entries.map(([, read]) => read),
			{ concurrency: 'unbounded' }
		);
		const data: Record<string, unknown> = {};
		let revision: number | null = null;
		let fetchedAt: string | null = null;
		for (const [i, result] of results.entries()) {
			if (result.kind === 'unavailable')
				return {
					summary,
					gate: {
						status: result.status,
						message: result.message,
						configured: status.configured,
						retryAfterSeconds: result.retryAfterSeconds,
						checkedAt: result.checkedAt
					},
					refused: null,
					data: null,
					revision: null,
					fetchedAt: null
				} as View<DataOf<R>>;
			if (result.kind === 'refused')
				return {
					summary,
					gate: null,
					refused: result,
					data: null,
					revision: null,
					fetchedAt: null
				} as View<DataOf<R>>;
			data[entries[i][0]] = result.data;
			if (i === 0) revision = result.revision;
			if (result.fetchedAt && (!fetchedAt || result.fetchedAt < fetchedAt))
				fetchedAt = result.fetchedAt;
		}
		return {
			summary,
			gate: null,
			refused: null,
			data: data as DataOf<R>,
			revision,
			fetchedAt
		} as View<DataOf<R>>;
	});

/** Fresh ids for each form on the page (Idempotency-Keys). */
export const requestIds = <K extends string>(...names: K[]) =>
	Object.fromEntries(names.map((name) => [name, crypto.randomUUID()])) as Record<K, string>;
