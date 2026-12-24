import { describe, expect, it, vi } from 'vite-plus/test';
import { once, problemText } from './action.js';

describe('what a change that did not go through says', () => {
	const failed = (status: number, message?: string) =>
		({ type: 'failure', status, data: message ? { message } : undefined, location: '' }) as const;
	it('gives the reason of a refusal', () => {
		expect(problemText(failed(409, 'It changed.'), true, 'Not saved.')).toBe('It changed.');
		expect(problemText(failed(422), true, 'Not saved.')).toBe('Not saved.');
	});
	it('never says "not saved" when the answer was lost, since it may have been', () => {
		expect(problemText(failed(503, "Couldn't log it."), true, 'Not saved.')).toMatch(
			/what was saved/
		);
	});
	it('says there is no connection when the page could not refresh either', () => {
		const lost = { type: 'error', error: { status: 503, message: '' } } as const;
		expect(problemText(lost, false, 'Not saved.')).toMatch(/No connection/);
	});
});

describe('a form that is on its way', () => {
	type Input = Parameters<ReturnType<typeof once>>[0];
	const tap = (formElement: { ariaBusy: string | null }) => {
		const cancel = vi.fn();
		return { cancel, input: { formElement, cancel } as unknown as Input };
	};
	const answer = { update: vi.fn(async () => {}) } as never;
	it('shows it until the answer is dealt with, and a second tap sends nothing', async () => {
		const form = { ariaBusy: null as string | null };
		const submit = vi.fn(() => () => {
			throw new Error('went wrong');
		});
		const answered = await once(submit)(tap(form).input);
		expect(form.ariaBusy).toBe('true');
		const second = tap(form);
		await once(submit)(second.input);
		expect(second.cancel).toHaveBeenCalled();
		expect(submit).toHaveBeenCalledTimes(1);
		await expect(async () => answered?.(answer)).rejects.toThrow('went wrong');
		expect(form.ariaBusy).toBeNull();
	});
	it('is free again when it was cancelled', async () => {
		const form = { ariaBusy: null as string | null };
		const { cancel, input } = tap(form);
		await once(({ cancel: stop }) => stop())(input);
		expect(cancel).toHaveBeenCalled();
		expect(form.ariaBusy).toBeNull();
	});
});
