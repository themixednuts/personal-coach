/**
 * Money over ynab-rs (Wave 2B, endpoints-phase-a "Money over ynab-rs"). Two layers:
 * - coach-server's own bodies: status, connection, outbox, groceries, and the envelope every
 *   proxied read comes in (`{status: "connected", revision, fetchedAt, source, data}`);
 * - ynab-rs's bodies inside `data` (milliunits, `YYYY-MM-DD`, `YYYY-MM`), kept by hand against
 *   ynab-rs's golden fixtures (`crates/coach-server/src/money/fixtures`, checked in
 *   `money.test.ts`) and its published schemas.
 * Keys the UI doesn't read are left out; decoding ignores them.
 */
import { Schema } from 'effect';

const text = Schema.NullOr(Schema.String);
const num = Schema.NullOr(Schema.Number);

/** States where nothing is known: never a figure, never $0. */
export const unavailableStates = [
	'notConnected',
	'budgetNotChosen',
	'reauthRequired',
	'scopeInsufficient',
	'maintenance',
	'unreachable'
] as const;
export type UnavailableState = (typeof unavailableStates)[number];

/** `{status, message, checkedAt, retryAfterSeconds?}`: any answer that isn't connected. */
export const NotConnected = Schema.Struct({
	status: Schema.Literals(unavailableStates),
	message: Schema.String,
	checkedAt: Schema.optionalKey(text),
	retryAfterSeconds: Schema.optionalKey(num)
});
export type NotConnected = typeof NotConnected.Type;

/** ynab-rs's error, passed through: `{code, message, retryable, details?}`. */
export const BudgetError = Schema.Struct({
	code: Schema.String,
	message: Schema.String,
	retryable: Schema.optionalKey(Schema.Boolean),
	details: Schema.optionalKey(Schema.NullOr(Schema.Record(Schema.String, Schema.Unknown)))
});
export type BudgetError = typeof BudgetError.Type;

export const Budget = Schema.Struct({
	budgetId: Schema.String,
	name: Schema.String,
	role: Schema.String,
	currencyCode: Schema.String,
	timeZone: Schema.String,
	lifecycleStatus: Schema.String,
	currentMonth: Schema.String,
	revision: Schema.Number
});
export type Budget = typeof Budget.Type;

const OutboxCounts = Schema.Struct({
	needsDetails: Schema.Number,
	waiting: Schema.Number,
	review: Schema.Number,
	/** Sent, with no answer to say whether they were saved. */
	outcomeUnknown: Schema.Number
});
export type OutboxCounts = typeof OutboxCounts.Type;

/** `GET /v1/money/status`: always 200; `status` says what is known. */
export const MoneyStatus = Schema.Struct({
	status: Schema.Literals(['connected', ...unavailableStates]),
	message: text,
	configured: Schema.Boolean,
	baseUrl: text,
	budget: Schema.NullOr(Budget),
	budgets: Schema.Array(Budget),
	scopes: Schema.Array(Schema.String),
	canWrite: Schema.Boolean,
	groceryCategoryIds: Schema.Array(Schema.String),
	connectedAt: text,
	checkedAt: Schema.optionalKey(text),
	outbox: OutboxCounts
});
export type MoneyStatus = typeof MoneyStatus.Type;

export const AuthorizeStart = Schema.Struct({ authorizeUrl: Schema.String });

export const outboxStates = ['needsDetails', 'waiting', 'review'] as const;

export const OutboxItem = Schema.Struct({
	id: Schema.String,
	operation: Schema.String,
	state: Schema.String,
	/** It was sent and no answer settled it, so it may already be in the budget. */
	outcomeUnknown: Schema.Boolean,
	method: Schema.String,
	path: Schema.String,
	body: Schema.Unknown,
	/** The revision it was prepared against, and the one it was last sent with. */
	ifMatch: Schema.optionalKey(text),
	sentIfMatch: Schema.optionalKey(text),
	/** The budget's revision with this change in it, once it is. */
	budgetRevision: Schema.optionalKey(num),
	attempts: Schema.Number,
	lastAttemptAt: text,
	lastError: text,
	reason: text,
	problem: Schema.optionalKey(Schema.Unknown),
	createdAt: Schema.String,
	appliedAt: text,
	discardedAt: text
});
export type OutboxItem = typeof OutboxItem.Type;

/** `GET /v1/money/outbox`: oldest first. */
export const Outbox = Schema.Struct({ items: Schema.Array(OutboxItem), counts: OutboxCounts });
export type Outbox = typeof Outbox.Type;

export const GroceryItem = Schema.Struct({
	transactionId: Schema.String,
	date: Schema.String,
	payee: Schema.String,
	memo: text,
	accountName: Schema.String,
	amountMilliunits: Schema.Number,
	transactionAmountMilliunits: Schema.Number
});
export type GroceryItem = typeof GroceryItem.Type;

/** `GET /v1/money/groceries` (connected). */
export const Groceries = Schema.Struct({
	status: Schema.Literal('connected'),
	categoryIds: Schema.Array(Schema.String),
	fetchedAt: Schema.optionalKey(text),
	message: Schema.optionalKey(text),
	items: Schema.Array(GroceryItem)
});
export type Groceries = typeof Groceries.Type;

export const PriceIds = Schema.Struct({ priceIds: Schema.Array(Schema.String) });

// ---- ynab-rs bodies (inside `data`) ----
// Words like a kind or a state are any text, so one we don't know yet never breaks a page. A key
// the page reads is required, so one that is gone fails the fixture test.

export const Category = Schema.Struct({
	id: Schema.String,
	name: Schema.String,
	kind: Schema.String,
	hidden: Schema.Boolean,
	/** The card or loan this money is set aside for. */
	linkedAccountId: text,
	assignedMilliunits: Schema.Number,
	activityMilliunits: Schema.Number,
	availableMilliunits: Schema.Number
});
export type Category = typeof Category.Type;

/** The kinds of account that can be added. */
export const accountKinds = ['cash', 'credit', 'tracking'] as const;

const AccountRef = Schema.Struct({
	id: Schema.String,
	name: Schema.String,
	kind: Schema.String,
	status: Schema.String,
	balanceMilliunits: Schema.Number
});
export type AccountRef = typeof AccountRef.Type;

/** `months/{YYYY-MM|current}`: the month plan. */
export const MonthPlan = Schema.Struct({
	name: Schema.String,
	actorRole: Schema.String,
	currencyCode: Schema.String,
	month: Schema.String,
	monthLabel: Schema.String,
	currentMonth: Schema.String,
	readyToAssignMilliunits: Schema.Number,
	assignedMilliunits: Schema.Number,
	activityMilliunits: Schema.Number,
	availableMilliunits: Schema.Number,
	revision: Schema.Number,
	groups: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			name: Schema.String,
			hidden: Schema.Boolean,
			categories: Schema.Array(Category)
		})
	),
	accounts: Schema.Array(AccountRef)
});
export type MonthPlan = typeof MonthPlan.Type;

/** `months/{m}/activity`: recent entries behind each category. */
export const MonthActivity = Schema.Struct({
	month: Schema.String,
	entries: Schema.Array(
		Schema.Struct({
			categoryId: Schema.String,
			transactionId: Schema.String,
			date: Schema.String,
			payee: Schema.String,
			amountMilliunits: Schema.Number,
			clearedStatus: Schema.String,
			fromSplit: Schema.Boolean
		})
	)
});
export type MonthActivity = typeof MonthActivity.Type;

const BankFeedRef = Schema.Struct({
	feedId: Schema.String,
	provider: Schema.String,
	lifecycle: Schema.String,
	lastSuccessfulAtMillis: num
});

/** `accounts`: open and closed. */
export const Accounts = Schema.Struct({
	revision: Schema.Number,
	accounts: Schema.Array(
		Schema.Struct({
			...AccountRef.fields,
			workingBalanceMilliunits: Schema.Number,
			clearedBalanceMilliunits: Schema.Number,
			unclearedBalanceMilliunits: Schema.Number,
			needsApprovalCount: Schema.Number,
			bankFeed: Schema.NullOr(BankFeedRef)
		})
	)
});
export type Accounts = typeof Accounts.Type;
export type Account = Accounts['accounts'][number];

export const SplitLine = Schema.Struct({
	id: Schema.String,
	memo: text,
	categoryKind: Schema.String,
	categoryId: text,
	categoryName: text,
	transferAccountId: text,
	amountMilliunits: Schema.Number
});
export type SplitLine = typeof SplitLine.Type;

const TransactionFields = {
	id: Schema.String,
	accountId: Schema.String,
	date: Schema.String,
	payee: Schema.String,
	memo: text,
	categoryKind: Schema.String,
	categoryId: text,
	categoryName: text,
	amountMilliunits: Schema.Number,
	clearedStatus: Schema.String,
	approved: Schema.Boolean,
	flag: text,
	transferId: text,
	transferAccountId: text,
	splitLines: Schema.Array(SplitLine),
	revision: Schema.Number
};

export const RegisterRow = Schema.Struct({
	...TransactionFields,
	transferAccountName: text,
	transferPeerClearedStatus: text,
	balanceAfterMilliunits: num
});
export type RegisterRow = typeof RegisterRow.Type;

export const RegisterCategory = Schema.Struct({
	id: Schema.String,
	groupName: Schema.String,
	name: Schema.String,
	kind: Schema.String,
	hidden: Schema.Boolean
});
export type RegisterCategory = typeof RegisterCategory.Type;

/** `accounts/{id}/register`. */
export const Register = Schema.Struct({
	currencyCode: Schema.String,
	today: Schema.String,
	revision: Schema.Number,
	selectedAccountId: Schema.String,
	accounts: Schema.Array(AccountRef),
	categories: Schema.Array(RegisterCategory),
	transactions: Schema.Array(RegisterRow),
	clearedBalanceMilliunits: Schema.Number,
	unclearedBalanceMilliunits: Schema.Number,
	matchingTransactionCount: Schema.Number,
	needsApprovalCount: Schema.Number,
	hasPreviousPage: Schema.Boolean,
	hasNextPage: Schema.Boolean
});
export type Register = typeof Register.Type;

/** `transactions?categoryId=`. */
export const Transactions = Schema.Struct({
	revision: Schema.Number,
	transactions: Schema.Array(
		Schema.Struct({
			...TransactionFields,
			accountName: Schema.String,
			categoryAmountMilliunits: num
		})
	),
	matchingTransactionCount: Schema.Number,
	hasNextPage: Schema.Boolean
});
export type Transactions = typeof Transactions.Type;

export const frequencies = ['once', 'daily', 'weekly', 'monthly', 'yearly'] as const;

export const ScheduledRow = Schema.Struct({
	id: Schema.String,
	accountId: Schema.String,
	payee: Schema.String,
	memo: text,
	categoryKind: Schema.String,
	categoryId: text,
	categoryName: text,
	transferAccountId: text,
	transferAccountName: text,
	amountMilliunits: Schema.Number,
	frequency: Schema.String,
	interval: num,
	status: Schema.String,
	nextOccurrenceDate: text,
	dueOccurrenceDates: Schema.Array(Schema.String),
	revision: Schema.Number
});
export type ScheduledRow = typeof ScheduledRow.Type;

/** `scheduled-transactions?throughDate=`: bills. */
export const Scheduled = Schema.Struct({
	revision: Schema.Number,
	today: Schema.String,
	throughDate: Schema.String,
	scheduledTransactions: Schema.Array(ScheduledRow)
});
export type Scheduled = typeof Scheduled.Type;

export const targetKinds = [
	'weekly',
	'monthly',
	'yearly',
	'custom',
	'credit-card-payment',
	'loan-payment'
] as const;
export const targetModes = ['monthly-until', 'balance-by-date'] as const;
export const weekdays = [
	'monday',
	'tuesday',
	'wednesday',
	'thursday',
	'friday',
	'saturday',
	'sunday'
] as const;
export const autoAssignStrategies = [
	'underfunded',
	'cover-overspending',
	'scheduled-outflows',
	'assigned-last-month',
	'spent-last-month',
	'average-spent',
	'reduce-overfunding'
] as const;
export type AutoAssignStrategy = (typeof autoAssignStrategies)[number];

export const Target = Schema.Struct({
	targetId: Schema.String,
	categoryId: Schema.String,
	kind: Schema.String,
	amountMilliunits: num,
	mode: text,
	dueMonth: text,
	weeklyWeekday: text,
	repeatYears: num,
	effectiveMonth: Schema.String,
	snoozedMonths: Schema.Array(Schema.String)
});
export type Target = typeof Target.Type;

/** `targets`: active targets. */
export const Targets = Schema.Struct({ targets: Schema.Array(Target) });

/** `targets/suggestions`: from past spending. */
export const TargetSuggestions = Schema.Struct({
	suggestions: Schema.Array(
		Schema.Struct({
			categoryId: Schema.String,
			name: Schema.String,
			kind: Schema.String,
			amountMilliunits: Schema.Number,
			dueMonth: text
		})
	)
});

/** `months/{m}/auto-assign/preview`. */
export const AutoAssignPreview = Schema.Struct({
	strategy: Schema.String,
	month: Schema.String,
	moves: Schema.Array(
		Schema.Struct({ categoryId: Schema.String, amountMilliunits: Schema.Number })
	),
	totalAssignedMilliunits: Schema.Number,
	readyToAssignAfterMilliunits: Schema.Number
});
export type AutoAssignPreview = typeof AutoAssignPreview.Type;

/** `reports/spending`. */
export const SpendingReport = Schema.Struct({
	month: Schema.String,
	monthLabel: Schema.String,
	totalSpendingMilliunits: Schema.Number,
	categories: Schema.Array(
		Schema.Struct({
			categoryId: text,
			name: Schema.String,
			groupName: text,
			amountMilliunits: Schema.Number,
			shareBasisPoints: Schema.Number
		})
	),
	trend: Schema.Array(
		Schema.Struct({
			month: Schema.String,
			monthLabel: Schema.String,
			spendingMilliunits: Schema.Number,
			incomeMilliunits: Schema.Number
		})
	)
});
export type SpendingReport = typeof SpendingReport.Type;

/** `reports/income-expense`. */
export const IncomeExpense = Schema.Struct({
	month: Schema.String,
	months: Schema.Array(
		Schema.Struct({
			month: Schema.String,
			monthLabel: Schema.String,
			incomeMilliunits: Schema.Number,
			spendingMilliunits: Schema.Number,
			netMilliunits: Schema.Number
		})
	)
});
export type IncomeExpense = typeof IncomeExpense.Type;

/** `reports/net-worth`. */
export const NetWorth = Schema.Struct({
	points: Schema.Array(
		Schema.Struct({
			month: Schema.String,
			monthLabel: Schema.String,
			netWorthMilliunits: Schema.Number
		})
	)
});
export type NetWorth = typeof NetWorth.Type;

/** `reports/age-of-money`: `days` is null until there is enough history. */
export const AgeOfMoney = Schema.Struct({ days: num, basedOnCount: Schema.Number });
export type AgeOfMoney = typeof AgeOfMoney.Type;

/** `accounts/{id}/reconciliation/preview`. */
export const ReconciliationPreview = Schema.Struct({
	accountName: Schema.String,
	asOfDate: Schema.String,
	externalBalanceMilliunits: Schema.Number,
	computedClearedBalanceMilliunits: Schema.Number,
	differenceMilliunits: Schema.Number,
	workingBalanceMilliunits: Schema.Number,
	eligibleTransactionCount: Schema.Number,
	revision: Schema.Number
});
export type ReconciliationPreview = typeof ReconciliationPreview.Type;

/** `payees`. */
export const Payees = Schema.Struct({
	payees: Schema.Array(
		Schema.Struct({
			payeeId: Schema.String,
			name: Schema.String,
			autoCategorize: Schema.Boolean,
			suggestedCategoryId: text
		})
	)
});
export type Payees = typeof Payees.Type;

/** `bank-feeds`. */
export const BankFeeds = Schema.Struct({
	manageUrl: Schema.String,
	feeds: Schema.Array(
		Schema.Struct({
			feedId: Schema.String,
			budgetAccountId: text,
			accountName: Schema.String,
			provider: Schema.String,
			lifecycle: Schema.String,
			lastSuccessfulAtMillis: num,
			dataAsOfMillis: num,
			balanceMilliunits: num,
			attention: Schema.Struct({
				lastSyncFailed: Schema.Boolean,
				paused: Schema.Boolean,
				unlinked: Schema.Boolean,
				reviewCount: Schema.Number
			}),
			needsAttention: Schema.Boolean
		})
	)
});
export type BankFeeds = typeof BankFeeds.Type;

export const BankItem = Schema.Struct({
	itemId: Schema.String,
	feedId: Schema.String,
	budgetAccountId: Schema.String,
	state: Schema.String,
	postedAtMillis: Schema.Number,
	amountMilliunits: Schema.Number,
	description: Schema.String,
	matchKind: Schema.String,
	transactionId: text,
	reviewRequired: Schema.Boolean,
	/** Where a settled item that has no entry stands with the starting balance. */
	standing: text,
	matchCandidates: Schema.Array(
		Schema.Struct({
			transactionId: Schema.String,
			date: Schema.String,
			payee: Schema.String,
			memo: Schema.String,
			amountMilliunits: Schema.Number,
			clearedStatus: Schema.String,
			approved: Schema.Boolean
		})
	)
});
export type BankItem = typeof BankItem.Type;

/** `bank-items?attention=`. */
export const BankItems = Schema.Struct({ items: Schema.Array(BankItem) });
export type BankItems = typeof BankItems.Type;
