import { describe, expect, it } from 'vite-plus/test';
import { problemText } from './action.js';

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
