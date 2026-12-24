/**
 * Money's forms end to end, minus the browser: a posted form goes through its page's action to a
 * scripted coach-server, and the pages are rendered with what comes back. An answer that never
 * came is never called a failure, and every change carries what ynab-rs asks for.
 */
import { afterEach, assert, beforeEach, describe, it, vi } from 'vite-plus/test';
import { isActionFailure, isRedirect } from '@sveltejs/kit';
import { render } from 'svelte/server';
import accountRegister from '../../../../crates/coach-server/src/money/fixtures/register.json';
import SyncStrip from '#lib/money/SyncStrip.svelte';
import { actions as account } from '../../../routes/money/account/[id]/+page.server.js';
import AccountPage from '../../../routes/money/account/[id]/+page.svelte';
import { actions as accounts } from '../../../routes/money/accounts/+page.server.js';
import AccountsPage from '../../../routes/money/accounts/+page.svelte';
import { actions as bank } from '../../../routes/money/bank/+page.server.js';
import BankPage from '../../../routes/money/bank/+page.svelte';
import { actions as plan } from '../../../routes/money/+page.server.js';
import GroceriesPage from '../../../routes/money/groceries/+page.svelte';
import { actions as sync } from '../../../routes/money/sync/+page.server.js';
import SyncPage from '../../../routes/money/sync/+page.svelte';

vi.mock('$app/env/private', () => ({
	COACH_API_URL: 'http://coach.test',
	COACH_INTERNAL_TOKEN: ''
}));
vi.mock('$app/state', () => ({ page: { url: new URL('http://web.test/money'), state: {} } }));

type Sent = { method: string; path: string; headers: Headers; body: Record<string, unknown> };
type Action = (event: never) => unknown;
type Reply = { status: number; body: unknown } | 'dropped';

const applied = { status: 'connected', outcome: 'applied', data: {} };
const key = 'form-key-0001';

/** Posts `fields` to `action`; coach-server answers `reply`, or drops the connection. */
async function post(
	action: unknown,
	fields: Record<string, string>,
	reply: Reply | ((sent: Sent) => Reply),
	{ enhanced = true, id = 'checking' } = {}
) {
	const sent: Sent[] = [];
	const form = new FormData();
	for (const [name, value] of Object.entries({ requestId: key, ...fields })) form.set(name, value);
	const coach = async (input: RequestInfo | URL, init?: RequestInit) => {
		const request = new Request(input, init);
		const text = await request.text();
		sent.push({
			method: request.method,
			path: new URL(request.url).pathname,
			headers: request.headers,
			body: text ? JSON.parse(text) : {}
		});
		const answer = typeof reply === 'function' ? reply(sent[sent.length - 1]) : reply;
		if (answer === 'dropped') throw new TypeError('fetch failed');
		return Response.json(answer.body, { status: answer.status });
	};
	vi.stubGlobal('fetch', coach);
	const event = {
		request: new Request('http://web.test/money', {
			method: 'POST',
			body: form,
			headers: enhanced ? { 'x-sveltekit-action': 'true' } : {}
		}),
		params: { id },
		fetch: coach
	};
	const answer: unknown = await Promise.resolve((action as Action)(event as never)).catch(
		(thrown: unknown) => thrown
	);
	return { sent, answer };
}

const failure = (answer: unknown) => {
	assert.isTrue(isActionFailure(answer), JSON.stringify(answer));
	return (answer as { data: Record<string, unknown> }).data;
};

const transaction = {
	mode: 'single',
	direction: 'outflow',
	amount: '12.50',
	date: '2026-12-10',
	payee: 'Corner Market',
	category: 'category:groceries'
};

beforeEach(() => vi.spyOn(console, 'error').mockImplementation(() => {}));
afterEach(() => {
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});

describe('an answer that never came', () => {
	it('may already be saved, and the form keeps its key', async () => {
		const { answer } = await post(account.add, transaction, 'dropped');
		const data = failure(answer);
		assert.include(String(data.message), 'may already be saved');
		assert.deepInclude(data, { form: 'add', uncertain: true, requestId: key });
	});

	it('a refusal is definite: nothing to keep', async () => {
		const { answer } = await post(account.add, transaction, {
			status: 422,
			body: {
				status: 'connected',
				outcome: 'rejected',
				error: { code: 'validation_error', message: 'Check the payee.', retryable: false }
			}
		});
		assert.deepEqual(failure(answer), { form: 'add', message: 'Check the payee.', reason: null });
	});

	it('says so for a cash entry and its details too', async () => {
		const cash = failure((await post(plan.expense, { amount: '6.40' }, 'dropped')).answer);
		assert.deepInclude(cash, { form: 'expense', uncertain: true, requestId: key });
		const details = { id: 'c1', accountId: 'checking', payee: 'Cafe', category: 'rta' };
		const completed = failure((await post(sync.complete, details, 'dropped')).answer);
		assert.deepInclude(completed, { form: 'item:c1', uncertain: true });
		assert.include(String(completed.message), 'may already be saved');
	});

	it('without JavaScript, a change that waits goes to where it is listed', async () => {
		const waiting = {
			status: 202,
			body: { status: 'unreachable', outcome: 'waitingToSync', message: 'Kept.' }
		};
		const { answer } = await post(account.add, transaction, waiting, { enhanced: false });
		assert.isTrue(isRedirect(answer));
		assert.strictEqual((answer as { location: string }).location, '/money/sync');
	});
});

describe('what each change carries', () => {
	const accepted = { status: 200, body: applied };

	it('new accounts, groups and categories are prepared against a revision', async () => {
		for (const [action, fields] of [
			[plan.addGroup, { name: 'Pets' }],
			[plan.addCategory, { name: 'Vet', groupId: 'bills' }],
			[accounts.addAccount, { name: 'Joint', kind: 'cash', date: '2026-12-10' }]
		] as const) {
			const { sent } = await post(action, { ...fields, revision: '7' }, accepted);
			assert.strictEqual(sent[0].headers.get('if-match'), '"rev-7"', sent[0].path);
		}
	});

	it("editing a transfer keeps its memo and both sides' cleared status", async () => {
		const { sent } = await post(
			account.editTransfer,
			{
				id: 't1',
				transferId: 'tr1',
				revision: '7',
				amount: '25.00',
				date: '2026-12-10',
				memo: '',
				fromCleared: 'cleared',
				toCleared: 'uncleared'
			},
			accepted
		);
		assert.deepEqual(sent[0].body, {
			date: '2026-12-10',
			amountMilliunits: 25_000,
			memo: '',
			fromClearedStatus: 'cleared',
			toClearedStatus: 'uncleared'
		});
	});

	it('editing a split keeps each line’s memo, blank ones included', async () => {
		const long = 'x'.repeat(300);
		const { sent } = await post(
			account.edit,
			{
				...transaction,
				id: 't1',
				revision: '7',
				mode: 'split',
				line0Category: 'category:groceries',
				line0Amount: '10.00',
				line0Memo: long,
				line1Category: 'rta',
				line1Amount: '2.50'
			},
			accepted
		);
		const lines = sent[0].body.splitLines as { memo: string }[];
		assert.deepEqual(
			lines.map((line) => line.memo),
			[long, '']
		);
	});
});

const counts = { needsDetails: 0, waiting: 0, review: 0, outcomeUnknown: 0 };
const summary = {
	connected: true,
	budgetName: 'Household Budget',
	currency: 'USD',
	currentMonth: '2026-12',
	timeZone: 'America/Chicago',
	canWrite: true,
	outbox: counts,
	groceryCategoryIds: []
};

describe('what the pages say', () => {
	it('the strip never calls a sent change "not in your budget"', () => {
		const waits = render(SyncStrip, { props: { counts: { ...counts, waiting: 1 } } }).body;
		assert.include(waits, 'Not in your budget');
		const sent = { ...counts, waiting: 1, outcomeUnknown: 1 };
		const unknown = render(SyncStrip, { props: { counts: sent } }).body;
		assert.notInclude(unknown, 'Not in your budget');
		assert.include(unknown, 'may already be saved');
	});

	const item = {
		id: 'w1',
		operation: 'addTransaction',
		state: 'waiting',
		outcomeUnknown: false,
		method: 'POST',
		path: 'transactions',
		body: { payee: 'Corner Market', amountMilliunits: -12_500, date: '2026-12-10' },
		attempts: 1,
		lastAttemptAt: null,
		lastError: 'unreachable',
		reason: null,
		problem: null,
		createdAt: '2026-12-10T10:00:00Z',
		appliedAt: null,
		discardedAt: null
	};
	const syncPage = (items: unknown[]) =>
		render(SyncPage, {
			props: {
				data: {
					summary,
					gate: null,
					outbox: { items, counts },
					accounts: [{ id: 'checking', name: 'Checking' }],
					groups: [{ name: 'Needs', categories: [{ id: 'groceries', name: 'Groceries' }] }],
					setAside: ['visa-payment'],
					bankItems: { 'bank-item:["feed","1"]': { description: 'DINER 0042', amount: -52_000 } },
					requestIds: {}
				},
				form: null
			} as never
		}).body;

	it('a sent change can only be discarded once the budget answers', () => {
		const discard = 'action="?/discard"';
		assert.include(syncPage([item]), discard);
		const unknown = syncPage([{ ...item, outcomeUnknown: true }]);
		assert.notInclude(unknown, discard);
		assert.include(unknown, 'may already be saved');
		assert.notInclude(unknown, 'None of this is in your budget');
	});

	it('a refused cash entry shows why and keeps what was entered', () => {
		const refused = syncPage([
			{
				...item,
				state: 'needsDetails',
				body: {
					...item.body,
					accountId: 'checking',
					categoryKind: 'category',
					categoryId: 'groceries'
				},
				problem: { code: 'validation_error', message: 'That category is hidden.' }
			}
		]);
		assert.include(refused, 'That category is hidden.');
		assert.match(refused, /name="payee"[^>]*maxlength="100"[^>]*value="Corner Market"/);
		assert.match(refused, /value="category:groceries" selected/);
	});

	it('a refused change says why, what to do, and that it won’t go again', () => {
		const refused = (reason: string | null, message: string, body = {}) =>
			syncPage([
				{ ...item, state: 'review', body: { ...item.body, ...body }, reason, problem: { message } }
			]);
		const path = `bank-items/${encodeURIComponent('bank-item:["feed","1"]')}/leave-out`;
		const bank = { ...item, operation: 'leaveOutBankItem', path, body: null, state: 'review' };
		assert.include(syncPage([bank]), 'Leave out bank item · DINER 0042');
		const locked = refused('reconciled', 'This transaction is reconciled.');
		assert.include(locked, "It's reconciled, so it's locked.");
		assert.include(locked, 'add the difference');
		assert.match(locked, /won't be sent again/);
		// ynab-rs's "Move money" is a transfer here.
		const aside = refused(null, 'To pay it, use Move money.', { categoryId: 'visa-payment' });
		assert.include(aside, 'then Add, then Transfer');
		const split = { splitLines: [{ categoryId: 'visa-payment' }] };
		assert.include(refused(null, 'No.', split), 'then Add, then Transfer');
	});

	it('itemised groceries lead to the kitchen until they are put away', () => {
		const groceriesPage = (names: string[] | null) =>
			render(GroceriesPage, {
				props: {
					data: {
						summary,
						gate: null,
						groceries: { kind: 'live', data: { items: [], categoryIds: ['g'] } },
						bought: names?.map((name) => ({ name })) ?? null
					},
					form: null
				} as never
			}).body;
		const link = 'href="/food/pantry#add-item"';
		const four = groceriesPage(['Egg', 'Rice', 'Milk', 'Oats', 'Beans']);
		assert.include(four, link);
		assert.include(four, 'Egg, Rice, Milk and 2 more');
		assert.notInclude(groceriesPage([]), link);
		// The kitchen didn't answer: nothing is claimed about it.
		assert.notInclude(groceriesPage(null), link);
	});

	const register = accountRegister.response.body;
	const accountPage = (row: Record<string, unknown>, form: unknown = null) =>
		render(AccountPage, {
			props: {
				data: {
					view: {
						summary,
						gate: null,
						refused: null,
						data: {
							register: { ...register, transactions: [{ ...register.transactions[0], ...row }] },
							payees: { payees: [] }
						},
						revision: 7,
						fetchedAt: null
					},
					account: register.accounts[0],
					filters: { page: 1, search: '', approval: 'all' },
					txId: 't1',
					today: '2026-12-10',
					requestIds: { add: 'fresh-key-0001' }
				},
				form
			} as never
		}).body;

	const transfer = {
		id: 't1',
		transferId: 'tr1',
		transferAccountId: 'savings',
		transferAccountName: 'Savings',
		amountMilliunits: 25_000,
		clearedStatus: 'uncleared',
		transferPeerClearedStatus: 'cleared',
		splitLines: []
	};

	it('a transfer form carries the cleared status of the side money leaves and the other', () => {
		// Money came in here, so the other account is the one it left.
		const page = accountPage(transfer);
		assert.match(page, /name="fromCleared"[^>]*value="cleared"/);
		assert.match(page, /name="toCleared"[^>]*value="uncleared"/);
		const locked = accountPage({ ...transfer, transferPeerClearedStatus: 'reconciled' });
		assert.notInclude(locked, 'action="?/editTransfer"');
	});

	it('a split form carries each line’s memo', () => {
		const line = {
			lineId: 'l1',
			memo: 'milk',
			categoryKind: 'category',
			categoryId: 'groceries',
			categoryName: 'Groceries',
			transferAccountId: null,
			amountMilliunits: -5_000
		};
		const page = accountPage({
			id: 't1',
			transferId: null,
			transferAccountId: null,
			categoryKind: 'split',
			clearedStatus: 'uncleared',
			splitLines: [line, { ...line, lineId: 'l2', memo: 'bread' }]
		});
		assert.match(page, /name="line0Memo"[^>]*value="milk"/);
		assert.match(page, /name="line1Memo"[^>]*value="bread"/);
	});

	it('only a form with no answer keeps its key', () => {
		const failed = { form: 'add', message: 'm' };
		assert.include(accountPage(transfer, failed), 'fresh-key-0001');
		const uncertain = accountPage(transfer, { ...failed, uncertain: true, requestId: key });
		assert.include(uncertain, key);
		assert.notInclude(uncertain, 'fresh-key-0001');
	});

	it('an entry can’t be filed under what is set aside for a card, but may keep it', () => {
		const card = {
			id: 'visa',
			groupName: 'Cards',
			name: 'Visa',
			kind: 'credit-payment',
			hidden: false,
			availableMilliunits: 0
		};
		register.categories.push(card);
		const row = { id: 't1', transferId: null, transferAccountId: null, clearedStatus: 'uncleared' };
		const other = accountPage({ ...row, categoryKind: 'ready-to-assign', categoryId: null });
		assert.notInclude(other, 'category:visa');
		const old = accountPage({ ...row, categoryKind: 'category', categoryId: 'visa' });
		assert.match(old, /value="category:visa" selected/);
		register.categories.pop();
	});

	it('an account is only offered to close when it is empty', () => {
		const money = accountPage({});
		assert.include(money, 'Close account…');
		assert.include(money, 'reconcile it to zero');
		assert.notInclude(money, 'action="?/status"');
	});

	it('an account of a kind it doesn’t know is still listed', () => {
		const accounts = [
			{
				id: 'gold',
				name: 'Gold bars',
				kind: 'metal',
				status: 'active',
				balanceMilliunits: 5_000,
				workingBalanceMilliunits: 5_000,
				clearedBalanceMilliunits: 5_000,
				unclearedBalanceMilliunits: 0,
				needsApprovalCount: 0,
				bankFeed: null
			}
		];
		const data = {
			view: { summary, gate: null, refused: null, data: { accounts: { accounts } }, revision: 7 },
			category: null,
			today: '2026-12-10',
			requestIds: {}
		};
		const page = render(AccountsPage, { props: { data, form: null } as never }).body;
		assert.include(page, 'Gold bars');
		assert.include(page, 'Other');
	});
});

describe('Bank review', () => {
	const base = {
		itemId: 'bank-item:["feed","1"]',
		feedId: 'feed',
		budgetAccountId: 'checking',
		state: 'posted',
		postedAtMillis: Date.UTC(2026, 11, 10),
		amountMilliunits: -52_000,
		description: 'DINER 0042',
		matchKind: 'none',
		transactionId: null,
		reviewRequired: true,
		standing: 'start-day',
		matchCandidates: [] as unknown[]
	};
	const candidate = {
		transactionId: 't1',
		date: '2026-12-09',
		payee: 'Diner',
		memo: '',
		amountMilliunits: -40_000,
		clearedStatus: 'uncleared',
		approved: true
	};
	const entry = {
		id: 't1',
		date: '2026-12-09',
		payee: 'Diner',
		memo: 'with Ana',
		categoryKind: 'category',
		categoryId: 'eating-out',
		amountMilliunits: -40_000,
		clearedStatus: 'uncleared',
		transferId: null,
		revision: 5
	};
	const bankPage = (item: object, entries: object = {}, form: unknown = null) =>
		render(BankPage, {
			props: {
				data: {
					view: {
						summary,
						gate: null,
						refused: null,
						revision: 7,
						fetchedAt: null,
						data: {
							items: { items: [{ ...base, ...item }] },
							feeds: { manageUrl: 'https://budget.test/connections', feeds: [] },
							accounts: { accounts: [{ id: 'checking', name: 'Checking' }] }
						}
					},
					entries,
					attention: 'review',
					requestIds: { item: 'fresh-key-0001' }
				},
				form
			} as never
		}).body;
	const does = (page: string) => [...page.matchAll(/action="\?\/(\w+)"/g)].map((m) => m[1]);

	it('offers the answers the budget takes', () => {
		assert.deepEqual(does(bankPage({ matchCandidates: [candidate] })), [
			'match',
			'add',
			'leaveOut'
		]);
		assert.deepEqual(does(bankPage({ standing: 'new' })), ['add']);
		assert.deepEqual(does(bankPage({ reviewRequired: false })), ['add']);
		assert.deepEqual(does(bankPage({ state: 'pending', reviewRequired: false })), []);
		const matched = { transactionId: 't1', standing: null };
		const known = { [base.itemId]: entry };
		assert.deepEqual(does(bankPage(matched, known)), ['useAmount', 'match', 'unmatch']);
		const locked = { [base.itemId]: { ...entry, clearedStatus: 'reconciled' } };
		assert.deepEqual(does(bankPage(matched, locked)), ['match', 'unmatch']);
		assert.deepEqual(does(bankPage({ ...matched, state: 'removed' }, known)), ['match', 'unmatch']);
		assert.deepEqual(does(bankPage({ state: 'something-new' })), []);
	});

	it('a refusal about an item that is no longer listed is still said', () => {
		const form = { form: 'item:another', message: 'That bank activity is in your Budget already.' };
		assert.include(bankPage({}, {}, form), 'in your Budget already');
	});

	const fields = { itemId: base.itemId, revision: '7' };
	const path = `/v1/money/budget/bank-items/${encodeURIComponent(base.itemId)}`;

	it('adds or leaves out against the budget the owner saw', async () => {
		for (const [action, end] of [
			[bank.add, 'add'],
			[bank.leaveOut, 'leave-out'],
			[bank.unmatch, 'unmatch']
		] as const) {
			const { sent } = await post(action, fields, { status: 200, body: applied });
			assert.strictEqual(sent[0].path, `${path}/${end}`);
			assert.strictEqual(sent[0].headers.get('if-match'), '"rev-7"');
		}
	});

	const { id: _, amountMilliunits: __, transferId: ___, revision: ____, ...state } = entry;
	const useAmount = {
		...fields,
		transactionId: 't1',
		entryRevision: '5',
		amountMilliunits: '-52000',
		entry: JSON.stringify(state)
	};
	const change = {
		id: 'w1',
		operation: 'editTransaction',
		state: 'applied',
		outcomeUnknown: false,
		method: 'PATCH',
		path: 'transactions/t1',
		body: {},
		attempts: 1,
		lastAttemptAt: null,
		lastError: null,
		reason: null,
		createdAt: '2026-12-10T10:00:00Z',
		appliedAt: '2026-12-10T10:00:00Z',
		discardedAt: null
	};

	it('takes the bank’s amount, then keeps the entry against exactly that change', async () => {
		const corrected = {
			status: 200,
			body: { ...applied, change: { ...change, budgetRevision: 8 } }
		};
		const { sent } = await post(bank.useAmount, useAmount, corrected);
		assert.deepEqual(
			sent.map((s) => [
				s.method,
				s.path,
				s.headers.get('if-match'),
				s.headers.get('idempotency-key')
			]),
			[
				['PATCH', '/v1/money/budget/transactions/t1', '"rev-5"', key],
				['POST', `${path}/match`, '"rev-8"', `${key}-keep`]
			]
		);
		assert.deepEqual(sent[0].body, { ...state, amountMilliunits: -52_000 });
	});

	it('keeps nothing until the amount is in', async () => {
		const waiting = {
			status: 202,
			body: { status: 'unreachable', outcome: 'waitingToSync', message: 'Kept.', change }
		};
		const kept = await post(bank.useAmount, useAmount, waiting);
		assert.strictEqual(kept.sent.length, 1);
		assert.deepInclude(kept.answer, { waiting: true });
		const dropped = await post(bank.useAmount, useAmount, (sent) =>
			sent.method === 'PATCH'
				? { status: 200, body: { ...applied, change: { ...change, budgetRevision: 8 } } }
				: 'dropped'
		);
		// The same form again is the same two changes, whichever of them had no answer.
		assert.deepInclude(failure(dropped.answer), { uncertain: true, requestId: key });
	});
});
