/**
 * Money's forms end to end, minus the browser: a posted form goes through its page's action to a
 * scripted coach-server, and the pages are rendered with what comes back. Every change carries
 * what ynab-rs asks for.
 */
import { afterEach, assert, beforeEach, describe, it, vi } from 'vite-plus/test';
import { render } from 'svelte/server';
import accountRegister from '../../../../crates/coach-server/src/money/fixtures/register.json';
import { actions as account } from '../../../routes/money/account/[id]/+page.server.js';
import AccountPage from '../../../routes/money/account/[id]/+page.svelte';
import { actions as accounts } from '../../../routes/money/accounts/+page.server.js';
import { actions as plan } from '../../../routes/money/+page.server.js';

vi.mock('$app/env/private', () => ({
	COACH_API_URL: 'http://coach.test',
	COACH_INTERNAL_TOKEN: ''
}));
vi.mock('$app/state', () => ({ page: { url: new URL('http://web.test/money') } }));

type Sent = { method: string; path: string; headers: Headers; body: Record<string, unknown> };
type Action = (event: never) => unknown;

const applied = { status: 'connected', outcome: 'applied', data: {} };
const key = 'form-key-0001';

/** Posts `fields` to `action`; coach-server answers `reply`, or drops the connection. */
async function post(
	action: unknown,
	fields: Record<string, string>,
	reply: { status: number; body: unknown } | 'dropped',
	{ enhanced = true, id = 'checking' } = {}
) {
	const sent: Sent[] = [];
	const form = new FormData();
	for (const [name, value] of Object.entries({ requestId: key, ...fields })) form.set(name, value);
	const event = {
		request: new Request('http://web.test/money', {
			method: 'POST',
			body: form,
			headers: enhanced ? { 'x-sveltekit-action': 'true' } : {}
		}),
		params: { id },
		fetch: async (input: RequestInfo | URL, init?: RequestInit) => {
			const request = new Request(input, init);
			const text = await request.text();
			sent.push({
				method: request.method,
				path: new URL(request.url).pathname,
				headers: request.headers,
				body: text ? JSON.parse(text) : {}
			});
			if (reply === 'dropped') throw new TypeError('fetch failed');
			return Response.json(reply.body, { status: reply.status });
		}
	};
	const answer: unknown = await Promise.resolve((action as Action)(event as never)).catch(
		(thrown: unknown) => thrown
	);
	return { sent, answer };
}

const transaction = {
	mode: 'single',
	direction: 'outflow',
	amount: '12.50',
	date: '2026-12-10',
	payee: 'Corner Market',
	category: 'category:groceries'
};

beforeEach(() => vi.spyOn(console, 'error').mockImplementation(() => {}));
afterEach(() => vi.restoreAllMocks());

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
	canWrite: true,
	outbox: counts,
	groceryCategoryIds: []
};

describe('what the pages say', () => {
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
});
