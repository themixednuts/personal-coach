/** What a Money form does with its answer: which requestId and figures the next submit has. */
import { applyAction, type SubmitFunction } from '$app/forms';
import { afterEach, assert, beforeEach, describe, expect, it, vi } from 'vite-plus/test';
import { refreshQuietly } from '#lib/ui/connection.svelte.js';
import { toast } from '#lib/ui/toast.svelte.js';
import { keyFor, submitChange } from './submit.js';

vi.mock('$app/forms', () => ({ applyAction: vi.fn(async () => {}) }));
vi.mock('#lib/ui/connection.svelte.js', () => ({ refreshQuietly: vi.fn(async () => true) }));

type Input = Parameters<SubmitFunction>[0];
type Answer = Parameters<Exclude<Awaited<ReturnType<SubmitFunction>>, void>>[0];

const busy = vi.fn();
const done = vi.fn();
const update = vi.fn(async () => {});

async function answered(result: unknown) {
	const formData = new FormData();
	formData.set('requestId', 'form-key-0001');
	const formElement = { dataset: { form: 'add' } };
	const answer = await submitChange(busy, done)({ formData, formElement } as unknown as Input);
	assert.isFunction(answer);
	if (answer) await answer({ result, update } as unknown as Answer);
}

beforeEach(() => vi.stubGlobal('location', { href: 'http://web.test/money' }));
afterEach(() => {
	vi.unstubAllGlobals();
	vi.clearAllMocks();
});

describe('a Money form', () => {
	it('done: closes, reloads the figures and says so', async () => {
		await answered({ type: 'success', data: { ok: true, message: 'Added.' } });
		expect(done).toHaveBeenCalledOnce();
		expect(refreshQuietly).toHaveBeenCalledOnce();
		assert.strictEqual(toast.current?.message, 'Added.');
	});

	it('refused: stays open with fresh figures and a new requestId', async () => {
		await answered({ type: 'failure', status: 409, data: { form: 'add', message: 'Changed.' } });
		expect(update).toHaveBeenCalledWith({ reset: false, refreshAll: true });
		expect(done).not.toHaveBeenCalled();
	});

	it('no answer from coach-server: nothing changes, so it is the same change again', async () => {
		await answered({ type: 'failure', status: 503, data: { form: 'add', uncertain: true } });
		expect(update).toHaveBeenCalledWith({ reset: false, refreshAll: false });
	});

	it('no answer from the web server: the form says it may be saved, not an error page', async () => {
		await answered({ type: 'error', error: new Error('network') });
		expect(update).not.toHaveBeenCalled();
		expect(applyAction).toHaveBeenCalledWith(
			expect.objectContaining({
				data: expect.objectContaining({
					form: 'add',
					uncertain: true,
					requestId: 'form-key-0001',
					message: expect.stringContaining('may already be saved')
				})
			})
		);
	});

	it('is busy only while it sends', async () => {
		await answered({ type: 'failure', status: 422, data: {} });
		assert.deepEqual(busy.mock.calls, [[true], [false]]);
	});
});

it('only the form without an answer sends its old requestId again', () => {
	const answer = { form: 'add', uncertain: true, requestId: 'kept' };
	assert.strictEqual(keyFor(answer, 'add', 'fresh'), 'kept');
	assert.strictEqual(keyFor(answer, 'reconcile', 'fresh'), 'fresh');
	assert.strictEqual(keyFor({ form: 'add', message: 'No.' }, 'add', 'fresh'), 'fresh');
	assert.strictEqual(keyFor(null, 'add', 'fresh'), 'fresh');
});

it('each of a page’s many forms has a key of its own, the same each time', () => {
	const one = keyFor(null, 'approve:t1', 'fresh');
	assert.strictEqual(keyFor(null, 'approve:t1', 'fresh'), one);
	assert.notStrictEqual(keyFor(null, 'approve:t2', 'fresh'), one);
	assert.match(String(one), /^fresh-[a-z0-9]+$/);
	assert.isUndefined(keyFor(null, 'approve:t1', undefined));
});
