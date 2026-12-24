import { describe, expect, it } from 'vite-plus/test';
import {
	askOf,
	bankDay,
	canLeaveOut,
	differenceOf,
	leftOutText,
	questionOf,
	whyFixed,
	type Activity,
	type Entry
} from './bank.js';
import { money } from '#lib/money.js';

const item = (changes: Partial<Activity> = {}): Activity => ({
	state: 'posted',
	standing: 'new',
	matchKind: 'none',
	transactionId: null,
	reviewRequired: true,
	amountMilliunits: -52_000,
	matchCandidates: [],
	...changes
});
const entry = (changes: Partial<Entry> = {}): Entry => ({
	amountMilliunits: -40_000,
	clearedStatus: 'uncleared',
	categoryKind: 'category',
	transferId: null,
	...changes
});
const write = (milliunits: number) => money(milliunits);

describe('what an item of bank activity asks', () => {
	const matched = { transactionId: 't1', standing: null, matchKind: 'manual' };
	const settled = { reviewRequired: false };
	it.each([
		['undecided', item()],
		['leftOut', item(settled)],
		['changed', item(matched)],
		['done', item({ ...matched, ...settled })],
		['held', item({ state: 'pending', ...settled })],
		['held', item({ state: 'pending', ...matched, ...settled })],
		['changed', item({ state: 'pending', ...matched })],
		['gone', item({ state: 'removed', ...matched })],
		['done', item({ state: 'removed', ...settled })],
		['unknown', item({ state: 'disputed' })]
	] as const)('%s', (ask, activity) => expect(askOf(activity)).toBe(ask));
});

describe('its day', () => {
	it('is the day the bank gave, or that moment where the budget is', () => {
		const zone = 'America/Chicago';
		expect(bankDay(Date.UTC(2026, 11, 11), zone)).toBe('2026-12-11');
		expect(bankDay(Date.UTC(2026, 11, 11, 12), zone)).toBe('2026-12-11');
		expect(bankDay(Date.UTC(2026, 11, 11, 3, 30), zone)).toBe('2026-12-10');
	});
});

describe('the question about something that settled', () => {
	const same = [{ amountMilliunits: -52_000 }];
	it('names the amount it was held for', () => {
		const held = item({ matchCandidates: [...same, { amountMilliunits: -40_000 }] });
		expect(questionOf(held, write)).toBe('It was −$40.00 before it settled. Is it one of these?');
	});
	it('says why the balance may count it already, and only then lets it be left out', () => {
		for (const [standing, words] of [
			['start-day', 'the day of your starting balance'],
			['before-start', 'before your starting balance'],
			['adjusted', 'when you reconciled after this']
		]) {
			const asked = item({ standing, matchCandidates: same });
			expect(questionOf(asked, write)).toContain(words);
			expect(questionOf(asked, write)).toContain('one of these');
			expect(canLeaveOut(asked)).toBe(true);
		}
		expect(questionOf(item({ standing: 'start-day' }), write)).not.toContain('one of these');
		expect(canLeaveOut(item())).toBe(false);
	});
	it('a standing it doesn’t know still gets a question and every answer', () => {
		const asked = item({ standing: 'something-new', matchCandidates: same });
		expect(questionOf(asked, write)).toContain('Is it one of these?');
		expect(canLeaveOut(asked)).toBe(true);
	});
	it('says why something was left out', () => {
		expect(leftOutText(item({ standing: 'before-start' }))).toContain('starting balance');
		expect(leftOutText(item({ standing: 'before-start', matchKind: 'ignored' }))).toBe(
			'Left out of your budget.'
		);
	});
});

describe('an entry the bank disagrees with', () => {
	const matched = item({ transactionId: 't1', standing: null });
	it('shows both amounts', () => {
		const { title, text } = differenceOf(matched, entry(), write);
		expect(title).toBe('Your entry says −$40.00, the bank −$52.00');
		expect(text).toContain('only if you say so');
	});
	it('says what to do when its amount can’t simply change', () => {
		expect(whyFixed(entry())).toBeNull();
		for (const [changes, words] of [
			[{ clearedStatus: 'reconciled' }, 'Add the difference'],
			[{ categoryKind: 'split' }, 'Change its lines'],
			[{ transferId: 'tr1' }, 'Change the transfer']
		] as const)
			expect(differenceOf(matched, entry(changes), write).text).toContain(words);
	});
	it('doesn’t claim an amount it couldn’t look up', () => {
		expect(differenceOf(matched, null, write).title).toBe('The bank changed its details');
	});
	it('says when the bank withdrew it', () => {
		const gone = differenceOf({ ...matched, state: 'removed' }, entry(), write);
		expect(gone.title).toContain("doesn't have this any more");
		expect(gone.text).toContain('Otherwise keep it');
	});
});
