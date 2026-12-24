/** Money's words: ynab-rs ids and coach-server states as the owner reads them. */

/**
 * ynab-rs's `details.reason` on a refused change, where its own message is about ids and revisions.
 * For the others (`lifecycle`, `bank_feed_changed`, `occurrence_changed`) the message says which of
 * several things it was, so it is shown as it is.
 */
const reasonText: Record<string, string> = {
	revision_changed: 'Your budget changed after this was prepared.',
	bank_import_matched: 'The bank matched this transaction after you opened it.',
	reconciled: "It's reconciled, so it's locked.",
	idempotency_key_reused: 'This was already sent with other details.',
	balance_mismatch: "The cleared balance isn't what the statement says."
};

/** What to do instead. */
const insteadText: Record<string, string> = {
	revision_changed: "Check how it is now, and make the change again if it's still right.",
	bank_import_matched: 'Compare it with what the bank says, then make your change again.',
	reconciled: 'To correct it, add the difference as a transaction of its own.',
	occurrence_changed: 'Check the bill: that date may be entered or skipped already.',
	idempotency_key_reused: 'Check your budget before you make it again.',
	balance_mismatch: 'Check the balance and what is cleared, or reconcile with an adjustment.',
	bank_feed_changed: 'Look at it again in Bank.'
};

export type Refusal = { message: string | null; reason: string | null };

/** Why the budget refused a change, and what to do instead when there is something. */
export function refusalOf({ message, reason }: Refusal) {
	const known = reason ? reasonText[reason] : undefined;
	const why = known ?? message ?? 'Your budget refused this change.';
	// ynab-rs names its own page for it.
	const unlink = reason === 'lifecycle' && /unlink/i.test(why);
	const instead = unlink
		? 'Bank connections are in your budget itself: Money › Bank has the link.'
		: reason
			? insteadText[reason]
			: undefined;
	return { why, instead: instead ?? null };
}

/** The same for a form that is still open; its page has the figures as they are now. */
export function refusalText(refusal: Refusal) {
	if (refusal.reason === 'revision_changed')
		return 'Your budget changed since you opened this. The figures are fresh now: check them and try again.';
	const { why, instead } = refusalOf(refusal);
	return instead ? `${why} ${instead}` : why;
}

/** The outbox's operation names. */
export const operationText: Record<string, string> = {
	assignMoney: 'Assign money',
	moveMoney: 'Move money',
	autoAssign: 'Auto-assign',
	createAccount: 'Add account',
	updateAccount: 'Edit account',
	reconcileAccount: 'Reconcile',
	createCategoryGroup: 'Add group',
	updateCategoryGroup: 'Edit group',
	createCategory: 'Add category',
	updateCategory: 'Edit category',
	setTarget: 'Set target',
	addTransaction: 'Add transaction',
	editTransaction: 'Edit transaction',
	reviewTransaction: 'Approve transaction',
	addTransfer: 'Add transfer',
	editTransfer: 'Edit transfer',
	removeTransfer: 'Remove transfer',
	addScheduledTransaction: 'Add bill',
	editScheduledTransaction: 'Edit bill',
	endScheduledTransaction: 'End bill',
	skipScheduledOccurrence: 'Skip bill',
	enterScheduledOccurrence: 'Enter bill',
	mergePayees: 'Merge payees',
	renamePayee: 'Rename payee',
	setPayeeAutoCategorize: 'Payee auto-category',
	deletePayee: 'Delete payee',
	snoozeTarget: 'Snooze target',
	endTarget: 'Remove target',
	matchBankItem: 'Match bank item',
	addBankItem: 'Add bank item',
	leaveOutBankItem: 'Leave out bank item',
	unmatchBankItem: 'Unmatch bank item'
};

export const operationLabel = (operation: string) =>
	operationText[operation] ??
	operation.replace(/([A-Z])/g, ' $1').replace(/^./, (c) => c.toUpperCase());

const revision = (tag: string | null | undefined) => tag?.match(/^"rev-(\d+)/)?.[1];

/** A change sent with a later revision than it was prepared against: only ever its owner's own. */
export const followedText = (item: { ifMatch?: string | null; sentIfMatch?: string | null }) => {
	const prepared = revision(item.ifMatch);
	const sent = revision(item.sentIfMatch);
	return prepared && sent && prepared !== sent
		? `Your own earlier changes went in first (version ${prepared} to ${sent}), then it was sent.`
		: null;
};

/** A change was sent and no answer came back. */
export const maySaved =
	'No answer came back, so this may already be saved. Send it again from here to find out: it is never saved twice.';

/**
 * The one budget status every screen shows. Without an address on the coach server nothing else
 * matters: an old sign-in can't be renewed, so it is "not set up", not "expired".
 */
export const gateKey = (gate: { status: string; configured: boolean }) =>
	gate.configured ? gate.status : 'notConfigured';

/** Why nothing is shown, as a title. */
export const gateTitle: Record<string, string> = {
	notConfigured: "Budget isn't set up",
	notConnected: 'Connect your budget',
	budgetNotChosen: 'Choose a budget',
	reauthRequired: 'Reconnect your budget',
	scopeInsufficient: 'Your budget refused access',
	maintenance: "Your budget isn't taking changes right now",
	unreachable: "Can't reach your budget"
};

/** The same in a word or two: the side bar, Today, Money's cards and Settings (never a figure). */
export const gateWord: Record<string, string> = {
	connected: 'Connected',
	notConfigured: 'Not set up',
	notConnected: 'Not connected',
	budgetNotChosen: 'No budget chosen',
	reauthRequired: 'Expired',
	scopeInsufficient: 'No access',
	maintenance: 'Paused',
	unreachable: 'Unreachable'
};

export const accountKindText: Record<string, string> = {
	cash: 'Cash',
	credit: 'Credit card',
	tracking: 'Tracking'
};

export const targetKindText: Record<string, string> = {
	weekly: 'Weekly',
	monthly: 'Monthly',
	yearly: 'Yearly',
	custom: 'Custom',
	'credit-card-payment': 'Card payment',
	'loan-payment': 'Loan payment'
};

export const strategyText: Record<string, string> = {
	underfunded: 'Underfunded targets',
	'cover-overspending': 'Cover overspending',
	'scheduled-outflows': 'Upcoming bills',
	'assigned-last-month': 'Assigned last month',
	'spent-last-month': 'Spent last month',
	'average-spent': 'Average spent',
	'reduce-overfunding': 'Reduce overfunding'
};

export const frequencyText: Record<string, string> = {
	once: 'Once',
	daily: 'Daily',
	weekly: 'Weekly',
	monthly: 'Monthly',
	yearly: 'Yearly'
};

const monthFormat = new Intl.DateTimeFormat('en-US', {
	month: 'long',
	year: 'numeric',
	timeZone: 'UTC'
});
export const monthLabel = (month: string) => monthFormat.format(new Date(`${month}-01T00:00:00Z`));

export function shiftMonth(month: string, by: number) {
	const [year, m] = month.split('-').map(Number);
	return new Date(Date.UTC(year, m - 1 + by, 1)).toISOString().slice(0, 7);
}

/** "2 min ago" style age of a timestamp, for "as of" lines. */
export function ago(iso: string | null, now = Date.now()) {
	if (!iso) return null;
	const seconds = Math.max(0, Math.round((now - Date.parse(iso)) / 1000));
	if (!Number.isFinite(seconds)) return null;
	if (seconds < 60) return 'just now';
	if (seconds < 3600) return `${Math.round(seconds / 60)} min ago`;
	if (seconds < 86_400) return `${Math.round(seconds / 3600)} h ago`;
	return `${Math.round(seconds / 86_400)} d ago`;
}
