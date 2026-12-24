import { expect, it } from 'vite-plus/test';
import {
	followedText,
	gateKey,
	gateTitle,
	gateWord,
	operationLabel,
	operationText,
	refusalOf,
	refusalText
} from './labels.js';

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

it('a refusal says what it was and what to do instead', () => {
	for (const reason of [
		'revision_changed',
		'bank_import_matched',
		'reconciled',
		'occurrence_changed',
		'idempotency_key_reused',
		'balance_mismatch',
		'bank_feed_changed'
	]) {
		const { why, instead } = refusalOf({ message: 'In the budget’s words.', reason });
		expect(why).toBeTruthy();
		expect(instead, reason).toBeTruthy();
	}
	// Which of several things it was is only in the budget's own words.
	const added = 'That bank activity is in your Budget already.';
	expect(refusalOf({ message: added, reason: 'bank_feed_changed' }).why).toBe(added);
	expect(refusalText({ message: 'Old.', reason: 'revision_changed' })).toMatch(/fresh now/);
});

it('closing an account that isn’t empty says so, never that the budget is closed', () => {
	const balance =
		'Checking still has a balance. Move that to another account, or reconcile it to zero, and then close it.';
	expect(refusalText({ message: balance, reason: 'lifecycle' })).toBe(balance);
	const bank =
		'A bank still brings activity into Checking. Unlink the bank under Connections, and then close the account.';
	expect(refusalText({ message: bank, reason: 'lifecycle' })).toMatch(/Money › Bank has the link/);
});

it('a reason or a change it doesn’t know still reads as something', () => {
	expect(refusalText({ message: 'Try it later.', reason: 'something_new' })).toBe('Try it later.');
	expect(refusalText({ message: null, reason: null })).toBeTruthy();
	expect(operationLabel('somethingNew')).toBe('Something New');
	expect(operationText).toMatchObject({ addBankItem: 'Add bank item' });
});
