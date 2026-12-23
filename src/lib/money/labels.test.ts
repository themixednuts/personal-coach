import { expect, it } from 'vite-plus/test';
import { followedText, gateKey, gateTitle, gateWord } from './labels.js';

it('is one status everywhere: without an address the budget is not set up, whatever else is known', () => {
	for (const status of ['notConnected', 'reauthRequired', 'unreachable'])
		expect(gateKey({ status, configured: false })).toBe('notConfigured');
	expect(gateKey({ status: 'reauthRequired', configured: true })).toBe('reauthRequired');
	for (const key of Object.keys(gateTitle)) expect(gateWord[key]).toBeTruthy();
});

it('says when a change was sent after your own earlier ones, and only then', () => {
	const sent = (ifMatch: string | null, sentIfMatch: string | null) =>
		followedText({ ifMatch, sentIfMatch });
	expect(sent('"rev-7.abc"', '"rev-9"')).toMatch(/your own earlier changes.*7 to 9/i);
	expect(sent('"rev-7.abc"', '"rev-7.abc"')).toBeNull();
	// A new transaction has no revision, and a change that is still waiting wasn't sent.
	expect(sent(null, null)).toBeNull();
	expect(sent('"rev-7"', null)).toBeNull();
});
