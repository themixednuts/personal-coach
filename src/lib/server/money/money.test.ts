/**
 * Money over ynab-rs: the contracts decode ynab-rs's golden fixtures (the same ones coach-server
 * tests its fake against), and the client reads every answer coach-server can give: live data,
 * each not-connected state (never a figure), ynab-rs refusals, and each write outcome.
 */
import { assert, describe, it } from '@effect/vitest';
import { Effect, Schema } from 'effect';
import { toMilliunits, money } from '#lib/money.js';
import { fakeCoachApi, json } from '../effect/testing.js';
import { budgetRead, budgetWrite, moneyStatus } from './api.js';
import {
	Accounts,
	BankFeeds,
	BankItem,
	BankItems,
	Budget,
	MonthActivity,
	MonthPlan,
	Register,
	Scheduled,
	SpendingReport,
	Transactions
} from './contracts.js';

type Exchange = {
	request: { method: string; path: string };
	response: { status: number; body: unknown };
};

const fixtures = import.meta.glob<Exchange>('/crates/coach-server/src/money/fixtures/*.json', {
	eager: true,
	import: 'default'
});
const fixture = (name: string) => fixtures[`/crates/coach-server/src/money/fixtures/${name}.json`];

const contracts: Record<string, Schema.Codec<unknown, unknown>> = {
	month: MonthPlan,
	'month-activity': MonthActivity,
	accounts: Accounts,
	register: Register,
	'scheduled-transactions': Scheduled,
	'spending-report': SpendingReport,
	'transactions-by-category': Transactions,
	'bank-feeds': BankFeeds,
	'bank-items': BankItems,
	budgets: Schema.Struct({ budgets: Schema.Array(Budget), scopes: Schema.Array(Schema.String) })
};

describe.skipIf(Object.keys(fixtures).length === 0)('ynab-rs golden fixtures decode', () => {
	for (const [name, contract] of Object.entries(contracts))
		it(name, () => {
			const exchange = fixture(name);
			assert.isDefined(exchange, `fixtures/${name}.json is missing`);
			const decoded = Schema.decodeUnknownExit(contract)(exchange.response.body);
			assert.strictEqual(
				decoded._tag,
				'Success',
				String(decoded._tag === 'Failure' ? decoded.cause : '')
			);
		});

	/** Fields whose words are the budget's to add to. */
	const words = new Set(
		'kind status state standing lifecycle provider role lifecycleStatus clearedStatus transferPeerClearedStatus categoryKind matchKind frequency flag'.split(
			' '
		)
	);
	const later = (value: unknown): unknown =>
		Array.isArray(value)
			? value.map(later)
			: value && typeof value === 'object'
				? {
						...Object.fromEntries(
							Object.entries(value).map(([name, inner]) => [
								name,
								words.has(name) && typeof inner === 'string' ? 'something-new' : later(inner)
							])
						),
						somethingNew: { of: ['any', 'shape'] }
					}
				: value;
	for (const [name, contract] of Object.entries(contracts))
		it(`${name} with fields and words we don't know yet`, () => {
			const decoded = Schema.decodeUnknownExit(contract)(later(fixture(name).response.body));
			assert.strictEqual(
				decoded._tag,
				'Success',
				String(decoded._tag === 'Failure' ? decoded.cause : '')
			);
		});

	it('a field that is gone is noticed', () => {
		const { items } = fixture('bank-items').response.body as { items: object[] };
		for (const key of Object.keys(BankItem.fields)) {
			const without = Object.fromEntries(Object.entries(items[0]).filter(([name]) => name !== key));
			assert.strictEqual(Schema.decodeUnknownExit(BankItem)(without)._tag, 'Failure', key);
		}
	});
});

const status = {
	status: 'connected',
	message: null,
	configured: true,
	baseUrl: 'https://budget.example.test',
	budget: {
		budgetId: 'household-budget',
		name: 'Household Budget',
		role: 'owner',
		currencyCode: 'USD',
		timeZone: 'America/Chicago',
		lifecycleStatus: 'active',
		currentMonth: '2026-12',
		revision: 7
	},
	budgets: [],
	scopes: ['budget:read', 'budget:write'],
	canWrite: true,
	groceryCategoryIds: [],
	connectedAt: '2026-12-10T10:00:00Z',
	outbox: { needsDetails: 0, waiting: 0, review: 0, outcomeUnknown: 0 }
};

const change = {
	id: 'w1',
	operation: 'assignMoney',
	state: 'waiting',
	outcomeUnknown: false,
	method: 'POST',
	path: 'months/2026-12/assignments',
	body: {},
	ifMatch: '"rev-7"',
	attempts: 1,
	lastAttemptAt: null,
	lastError: 'unreachable',
	reason: null,
	problem: null,
	createdAt: '2026-12-10T10:00:00Z',
	appliedAt: null,
	discardedAt: null
};

describe('budget reads', () => {
	it.effect('a connected answer is live data with its revision', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(() =>
				json({
					status: 'connected',
					budgetId: 'household-budget',
					revision: 7,
					fetchedAt: '2026-12-10T10:00:00Z',
					source: 'live',
					data: fixture('month')?.response.body
				})
			);
			const read = yield* Effect.provide(budgetRead('months/2026-12', MonthPlan), api.layer);
			assert.strictEqual(read.kind, 'live');
			if (read.kind === 'live') {
				assert.strictEqual(read.revision, 7);
				assert.strictEqual(read.data.readyToAssignMilliunits, 700000);
			}
			assert.strictEqual(new URL(api.seen[0].url).pathname, '/v1/money/budget/months/2026-12');
		})
	);

	for (const [state, http] of [
		['notConnected', 409],
		['budgetNotChosen', 409],
		['reauthRequired', 401],
		['scopeInsufficient', 403],
		['maintenance', 503],
		['unreachable', 503]
	] as const)
		it.effect(`${state} is a state with the server's message, never figures`, () =>
			Effect.gen(function* () {
				const api = fakeCoachApi(() =>
					json(
						{
							status: state,
							message: `msg ${state}`,
							checkedAt: '2026-12-10T10:00:00Z',
							...(state === 'maintenance' ? { retryAfterSeconds: 120 } : {})
						},
						http
					)
				);
				const read = yield* Effect.provide(budgetRead('accounts', Accounts), api.layer);
				assert.deepStrictEqual(read.kind, 'unavailable');
				if (read.kind === 'unavailable') {
					assert.strictEqual(read.status, state);
					assert.strictEqual(read.message, `msg ${state}`);
					assert.strictEqual(read.retryAfterSeconds, state === 'maintenance' ? 120 : null);
					assert.notProperty(read, 'data');
				}
			})
		);

	it.effect("ynab-rs's own 404 is a refusal with its code", () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(() =>
				json(
					{
						status: 'connected',
						error: {
							code: 'not_found',
							message: 'No such account.',
							retryable: false,
							details: { resource: 'account' }
						}
					},
					404
				)
			);
			const read = yield* Effect.provide(budgetRead('accounts/x/register', Register), api.layer);
			assert.deepInclude(read, {
				kind: 'refused',
				httpStatus: 404,
				code: 'not_found',
				message: 'No such account.'
			});
		})
	);

	it.effect('status decodes with the outbox counts', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(() => json(status));
			const read = yield* Effect.provide(moneyStatus(), api.layer);
			assert.strictEqual(read.status, 'connected');
			assert.strictEqual(read.budget?.currentMonth, '2026-12');
		})
	);
});

describe('budget writes', () => {
	const assign = budgetWrite('POST', 'months/2026-12/assignments', {
		requestId: '4c0f6f7e-8d55-4b5e-9a65-2a1c0b7f3d10',
		revision: 7,
		body: { categoryId: 'groceries', assignedMilliunits: 300000, previousAssignedMilliunits: 0 }
	});

	it.effect('sends the Idempotency-Key and If-Match, and reads applied', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(() =>
				json(
					{
						status: 'connected',
						outcome: 'applied',
						data: fixture('assignment')?.response.body,
						change: { ...change, state: 'applied' }
					},
					201
				)
			);
			const result = yield* Effect.provide(assign, api.layer);
			assert.strictEqual(result.kind, 'applied');
			assert.strictEqual(
				api.seen[0].headers['idempotency-key'],
				'4c0f6f7e-8d55-4b5e-9a65-2a1c0b7f3d10'
			);
			assert.strictEqual(api.seen[0].headers['if-match'], '"rev-7"');
			assert.strictEqual(api.seen.length, 1);
		})
	);

	it.effect('waitingToSync is kept, not applied (202)', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(() =>
				json(
					{
						status: 'unreachable',
						outcome: 'waitingToSync',
						message: "Saved here, waiting to sync. It isn't in your budget or balances yet.",
						change
					},
					202
				)
			);
			const result = yield* Effect.provide(assign, api.layer);
			assert.deepInclude(result, { kind: 'waitingToSync', status: 'unreachable' });
		})
	);

	it.effect('a refusal now keeps its reason (409 revision_changed)', () =>
		Effect.gen(function* () {
			const refused = fixture('error-revision-conflict')?.response.body as { error: unknown };
			const api = fakeCoachApi(() =>
				json(
					{
						status: 'connected',
						outcome: 'rejected',
						error: refused.error,
						change: { ...change, state: 'rejected' }
					},
					409
				)
			);
			const result = yield* Effect.provide(assign, api.layer);
			assert.deepInclude(result, {
				kind: 'rejected',
				httpStatus: 409,
				code: 'revision_conflict',
				reason: 'revision_changed'
			});
		})
	);

	it.effect('a write is never retried by the client', () =>
		Effect.gen(function* () {
			const api = fakeCoachApi(() => 'network', { retries: 3 });
			const error = yield* Effect.flip(Effect.provide(assign, api.layer));
			assert.strictEqual(error._tag, 'CoachNetworkError');
			assert.strictEqual(api.seen.length, 1);
		})
	);
});

describe('amounts', () => {
	it('parses typed amounts exactly', () => {
		assert.strictEqual(toMilliunits('6.40'), 6400);
		assert.strictEqual(toMilliunits('$1,250'), 1_250_000);
		assert.strictEqual(toMilliunits('-20'), -20_000);
		assert.strictEqual(toMilliunits('−0.05'), -50);
		assert.strictEqual(toMilliunits('0.1'), 100);
		assert.isNull(toMilliunits('6.405'));
		assert.isNull(toMilliunits('six'));
		assert.isNull(toMilliunits(''));
	});
	it('formats milliunits with a true minus', () => {
		assert.strictEqual(money(-60000), '−$60.00');
		assert.strictEqual(money(25000, { signed: true }), '+$25.00');
		assert.strictEqual(money(940000), '$940.00');
	});
});
