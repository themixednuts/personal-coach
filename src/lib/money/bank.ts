/**
 * What the bank says next to what the budget has: which question each item of bank activity asks,
 * and in what words. The budget decides which answers it takes (ynab-rs docs/budget-api.md, "Bank
 * feeds and the review queue").
 */
import { clockIn } from '#lib/dates.js';

type Candidate = { amountMilliunits: number };
export type Activity = {
	state: string;
	standing: string | null;
	matchKind: string;
	transactionId: string | null;
	reviewRequired: boolean;
	amountMilliunits: number;
	matchCandidates: readonly Candidate[];
};
/** The entry an item is matched with. */
export type Entry = {
	amountMilliunits: number;
	clearedStatus: string;
	categoryKind: string;
	transferId: string | null;
};

export type Ask =
	/** Settled, and in no balance until the owner says what it is. */
	| 'undecided'
	/** Matched, and the bank now says something else than the entry. */
	| 'changed'
	/** Matched, and the bank doesn't have it any more. */
	| 'gone'
	/** Settled, and kept out of the budget. */
	| 'leftOut'
	/** Not settled yet, with or without an entry. */
	| 'held'
	/** In the budget, or nothing came of it. */
	| 'done'
	/** A state this app doesn't know. */
	| 'unknown';

export function askOf(item: Activity): Ask {
	const matched = item.transactionId !== null;
	switch (item.state) {
		case 'posted':
			if (matched) return item.reviewRequired ? 'changed' : 'done';
			return item.reviewRequired ? 'undecided' : 'leftOut';
		case 'pending':
			return matched && item.reviewRequired ? 'changed' : 'held';
		case 'removed':
			return matched && item.reviewRequired ? 'gone' : 'done';
		default:
			return 'unknown';
	}
}

/** Which item a change is an answer about, from its path ("bank-items/{itemId}/match"). */
export function answeredItem(path: string) {
	const id = /^bank-items\/([^/]+)\//.exec(path)?.[1];
	return id ? decodeURIComponent(id) : null;
}

const HALF_DAY = 12 * 60 * 60 * 1000;
/**
 * The day of something at a bank, as the budget reads it: feeds give most days as midnight or noon
 * in UTC, which are that day everywhere. Any other moment is a day in the budget's time zone.
 */
export const bankDay = (millis: number, timeZone: string) =>
	clockIn(new Date(millis).toISOString(), millis % HALF_DAY === 0 ? 'UTC' : timeZone).slice(0, 10);

/** What to ask about something that settled and isn't in the budget. */
export function questionOf(item: Activity, money: (milliunits: number) => string) {
	const some = item.matchCandidates.length > 0;
	// A candidate has the item's amount, or the one it was held for.
	const held = item.matchCandidates.find((c) => c.amountMilliunits !== item.amountMilliunits);
	if (held) return `It was ${money(held.amountMilliunits)} before it settled. Is it one of these?`;
	const or = some ? 'Is it one of these, or did that' : 'Did that';
	switch (item.standing) {
		case 'start-day':
			return `It's from the day of your starting balance. ${or} balance count it already?`;
		case 'before-start':
			return "It's from before your starting balance, which counts it already. Is it one of these?";
		case 'adjusted':
			return `You made up a difference when you reconciled after this. ${or} count it already?`;
	}
	return some ? "This isn't in your budget yet. Is it one of these?" : "This isn't in your budget.";
}

/** Only what a balance may count already can be left out: anything new has to go somewhere. */
export const canLeaveOut = (item: Activity) => item.standing !== 'new';

/** Why something is kept out of the budget. */
export const leftOutText = (item: Activity) =>
	item.standing === 'before-start' && item.matchKind === 'none'
		? "Left out: it's from before your starting balance, which counts it already."
		: 'Left out of your budget.';

/** What the bank and the entry it is matched with disagree about, and what can be done. */
export function differenceOf(
	item: Activity,
	entry: Entry | null,
	money: (milliunits: number) => string
) {
	if (askOf(item) === 'gone')
		return {
			title: "The bank doesn't have this any more",
			text: "A charge that was only held can be let go, or settle as something else. If it never happened, remove your entry in your budget itself: that can't be done from here. Otherwise keep it."
		};
	if (item.state === 'posted' && entry && entry.amountMilliunits !== item.amountMilliunits)
		return {
			title: `Your entry says ${money(entry.amountMilliunits)}, the bank ${money(item.amountMilliunits)}`,
			text:
				whyFixed(entry) ??
				'A tip or a fuel hold can do that. Your entry changes only if you say so.'
		};
	return {
		title: 'The bank changed its details',
		text: entry
			? 'Your entry is as it was. Keep it if it’s right, or unmatch it.'
			: 'Compare your entry with it. Correct it in the account if needed, then keep it, or unmatch it.'
	};
}

/** Why an entry can't simply take the bank's amount, and what to do instead. */
export function whyFixed(entry: Entry) {
	if (entry.clearedStatus === 'reconciled')
		return "Your entry is reconciled, so it's locked. Add the difference as a transaction of its own, then keep this one.";
	if (entry.categoryKind === 'split')
		return 'Your entry is split. Change its lines in the account, then come back and keep it.';
	if (entry.categoryKind === 'transfer' || entry.transferId !== null)
		return 'Your entry is one side of a transfer. Change the transfer in the account, then come back and keep it.';
	return null;
}
