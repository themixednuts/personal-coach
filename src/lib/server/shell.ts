/**
 * The app shell's read model: Today's line (from `/v1/schedule/day`), what each area's primary
 * button acts on
 * and one live status per area pill. Every status comes from a real read; a source that is
 * unreachable leaves its pill without a status instead of guessing. A source whose answer breaks
 * its contract fails the shell (502): drift is never shown as "unknown".
 */
import type { RequestEvent } from '@sveltejs/kit';
import { Duration, Effect } from 'effect';
import { dayName, isoDay, plusDays } from '#lib/dates.js';
import { eatenText } from '#lib/intake.js';
import { workoutsNow } from '#lib/fitness/today.js';
import { workoutTimes } from '#lib/fitness/when.js';
import { billsText, billsThrough, type BillsNow } from '#lib/money/bills.js';
import { gateKey, gateWord } from '#lib/money/labels.js';
import { money as amount } from '#lib/money.js';
import type { TabId } from '#lib/workspaces.js';
import { readAgenda, readExpected, type Agenda } from './agenda.js';
import { readWeights, type Weights } from './body.js';
import { readSummary } from './career.js';
import { whenAvailable, type CoachError } from './effect/errors.js';
import { runLoad } from './effect/sveltekit.js';
import { readGoal } from './goals.js';
import { budgetRead, moneyStatus } from './money/api.js';
import { MonthPlan, Scheduled } from './money/contracts.js';
import { readAgain, readDiary, today } from './nutrition.js';
import { daySummary, readPlan, type DaySummary } from './plan.js';

/** A tab's live status (desktop sidebar meta) and its phone badge, both from real reads. */
export type RailStatus = { text: string; hot?: boolean; badge?: number };

/** Next preferred training day after today, e.g. "Sat"; null when the plan names none. */
function nextTrainingDay(preferred: readonly string[], day: string) {
	for (let ahead = 1; ahead <= 7; ahead++) {
		const name = dayName(plusDays(day, ahead)).slice(0, 3);
		if (preferred.includes(name.toLowerCase())) return name;
	}
	return null;
}

const blockFor = (agenda: Agenda | null, areas: string[]) =>
	agenda?.blocks.find((b) => areas.includes(b.area)) ?? null;

/**
 * One "At a glance" card. `value` is a number to show with `unit`, or words when the number is
 * unknown (never a zero). `hot` marks something that needs a decision soon. What the owner hasn't
 * set up or logged has no card: Today says what to do next, and each area says how to start. Nor
 * has what the schedule under them lists.
 */
export type Glance = {
	id: 'energy' | 'weight' | 'workout' | 'money' | 'bills';
	label: string;
	value: string;
	unit?: string;
	note: string;
	href: string;
	hot?: boolean;
	known: boolean;
};

/** The budget now: what's left to assign and the bills of the next week, or the word for why not. */
type MoneyNow =
	| { known: true; toAssign: string; bills: BillsNow | null }
	| { known: false; word: string; setUp: boolean };

/**
 * Asks the budget, which is another server: every page waits for the shell, so after a second and a
 * half it goes on without the figures.
 */
const readMoney = Effect.gen(function* () {
	const through = plusDays(today(), 7);
	const [read, scheduled] = yield* Effect.all(
		[
			whenAvailable(budgetRead('months/current', MonthPlan)),
			whenAvailable(budgetRead(`scheduled-transactions?throughDate=${through}`, Scheduled))
		],
		{ concurrency: 'unbounded' }
	);
	if (read?.kind === 'live') {
		const currency = read.data.currencyCode;
		const rows = scheduled?.kind === 'live' ? scheduled.data : null;
		return {
			known: true,
			toAssign: amount(read.data.readyToAssignMilliunits, { currency }),
			bills: rows && {
				due: billsThrough(rows.scheduledTransactions, rows.today),
				soon: billsThrough(rows.scheduledTransactions, through),
				through,
				currency
			}
		} as MoneyNow;
	}
	if (read?.kind !== 'unavailable') return null;
	// The read can't tell a sign-in that ran out from a budget that was never set up; the status can.
	const status =
		read.status === 'reauthRequired' || read.status === 'notConnected'
			? yield* whenAvailable(moneyStatus())
			: null;
	const key = gateKey({ status: read.status, configured: status?.configured ?? true });
	return {
		known: false,
		word: gateWord[key] ?? 'Not connected',
		setUp: key !== 'notConfigured' && key !== 'notConnected'
	} as MoneyNow;
}).pipe(
	Effect.timeoutOrElse({
		duration: Duration.millis(1500),
		orElse: () => Effect.succeed(null)
	})
);

const fmt = (n: number) => new Intl.NumberFormat('en-US').format(Math.round(n));

function readGlance(input: {
	agenda: Agenda | null;
	fitness: DaySummary | null;
	calories:
		| {
				target: number | null;
				known: number | null;
				estimated: number;
				missing: number;
				remaining: number | null;
		  }
		| undefined;
	/** The owner switched calories and protein off. */
	numbersOff: boolean;
	/** Something was eaten after midnight, so this isn't what the calendar day has. */
	sinceWaking: boolean;
	weights: Weights | null;
	money: MoneyNow | null;
	/** The plan has its own days. Without them no day is a rest day. */
	trainingDays: boolean;
}): Glance[] {
	const { agenda, fitness, calories, numbersOff, sinceWaking, weights, money, trainingDays } =
		input;
	const cards: Glance[] = [];

	if (numbersOff) {
		// Nothing about energy, not even that it isn't known.
	} else if (
		calories &&
		calories.target !== null &&
		calories.remaining !== null &&
		!calories.missing
	)
		cards.push({
			id: 'energy',
			label: 'Energy left',
			value: `${calories.estimated ? 'about ' : ''}${fmt(calories.remaining)}`,
			unit: 'kcal',
			note: `of ${fmt(calories.target)} · ${eatenText(calories, fmt(calories.known ?? 0))} eaten${sinceWaking ? ' since you woke up' : ''}`,
			href: '/food',
			known: true
		});
	else if (!calories || calories.target !== null)
		cards.push({
			id: 'energy',
			label: 'Energy left',
			value: 'Unknown',
			note: calories ? 'Some entries have no energy' : "Your diary didn't answer",
			href: '/food',
			known: false
		});
	else if (calories.known)
		cards.push({
			id: 'energy',
			label: 'Energy',
			value: eatenText(calories, fmt(calories.known)),
			unit: 'kcal',
			note: sinceWaking ? 'eaten since you woke up' : 'eaten today',
			href: '/food',
			known: true
		});

	const latest = weights?.trend.latest ?? null;
	const tenth = (n: number) =>
		n.toLocaleString('en-US', { minimumFractionDigits: 1, maximumFractionDigits: 1 });
	if (latest)
		cards.push({
			id: 'weight',
			label: 'Weight',
			value: tenth(latest.weightLb),
			unit: 'lb',
			note: [
				weights?.trend.avg7dLb != null
					? `7-day avg ${tenth(weights.trend.avg7dLb)}`
					: 'One reading so far',
				weights?.water && 'some may be water'
			]
				.filter(Boolean)
				.join(' · '),
			// Not weighed today: a tap goes on to typing it, with the trend behind it.
			href: isoDay(latest.measuredAt) === today() ? '/train/body' : '/train/body#weigh',
			known: true
		});
	else if (!weights)
		cards.push({
			id: 'weight',
			label: 'Weight',
			value: 'Unknown',
			note: "Your log didn't answer",
			href: '/train/body',
			known: false
		});

	const workout = blockFor(agenda, ['fitness']);
	const done = fitness && workoutsNow(fitness, !!agenda?.evening);
	if (fitness?.active)
		cards.push({
			id: 'workout',
			label: 'Workout',
			value: !fitness.active.live ? 'Open' : fitness.active.live.pause ? 'Paused' : 'Live',
			note: fitness.active.title,
			href: '/train/workout',
			hot: true,
			known: true
		});
	else if (done?.finished.length)
		cards.push({
			id: 'workout',
			label: 'Workout',
			value: 'Done',
			note: [
				done.finished.length === 1 && workoutTimes(done.finished[0]),
				`${done.sets} ${done.sets === 1 ? 'set' : 'sets'}`
			]
				.filter(Boolean)
				.join(' · '),
			href: '/train/history',
			known: true
		});
	else if (!agenda || !fitness || agenda.failedSources.includes('fitness'))
		cards.push({
			id: 'workout',
			label: 'Workout',
			value: 'Unknown',
			note: "Your plan didn't answer",
			href: '/train',
			known: false
		});
	else if (trainingDays && !workout && !agenda.evening)
		cards.push({
			id: 'workout',
			label: 'Workout',
			value: 'Rest day',
			note: 'Nothing planned today',
			href: '/train',
			known: false
		});

	const budget = money && !money.known ? { value: money.word, note: 'Your budget' } : null;
	if (!money || money.known || money.setUp) {
		cards.push({
			id: 'money',
			label: 'Money',
			value: money?.known ? money.toAssign : (budget?.value ?? 'Unknown'),
			note: money?.known ? 'to assign' : (budget?.note ?? "Your budget didn't answer"),
			href: '/money',
			known: !!money?.known
		});
		cards.push({
			id: 'bills',
			label: 'Bills due',
			href: '/money/bills',
			...(budget ? { ...budget, known: false } : billsText(money?.known ? money.bills : null))
		});
	}

	return cards;
}

/**
 * A source the shell can do without. Every screen waits for the shell, so one that hangs is unknown
 * after three seconds instead of holding the app for as long as its own screen would wait.
 */
const soon = <A, R>(read: Effect.Effect<A, CoachError, R>) =>
	whenAvailable(read).pipe(
		Effect.timeoutOrElse({ duration: Duration.seconds(3), orElse: () => Effect.succeed(null) })
	);

export async function readShell(event: Pick<RequestEvent, 'fetch' | 'request'>) {
	const day = today();
	// Each source is optional (its pill goes quiet); a contract mismatch fails the shell.
	const [agenda, diary, goal, weights, plan, fitness, career, expected, again, money] =
		await runLoad(
			event,
			Effect.all(
				[
					soon(readAgenda),
					soon(readDiary(day)),
					soon(readGoal),
					soon(readWeights(30)),
					soon(readPlan),
					soon(daySummary(day)),
					soon(readSummary(day)),
					soon(readExpected),
					soon(readAgain),
					readMoney
				],
				{ concurrency: 'unbounded' }
			)
		);

	const status: Partial<Record<TabId, RailStatus>> = {};
	if (agenda?.remaining) status.today = { text: `${agenda.remaining} ahead` };

	const done = fitness && workoutsNow(fitness, !!agenda?.evening);
	if (fitness?.active)
		status.train = !fitness.active.live
			? { text: 'open' }
			: { text: fitness.active.live.pause ? 'paused' : 'live', hot: true };
	else if (done?.finished.length)
		status.train = {
			text: `done · ${done.sets} ${done.sets === 1 ? 'set' : 'sets'}`
		};
	else {
		const block = blockFor(agenda, ['fitness']);
		const next = plan ? nextTrainingDay(plan.preferredDays, day) : null;
		if (block) status.train = { text: /^\d/.test(block.start) ? block.start : 'today' };
		else if (next) status.train = { text: next };
	}

	// Energy left only when there is a target and every entry's energy is known.
	const calories = (diary?.whileUp ?? diary)?.nutrients.find((n) => n.label === 'Calories');
	const numbersOff = goal?.goal.foodNumbersOff ?? false;
	if (
		!numbersOff &&
		calories &&
		calories.target !== null &&
		calories.remaining !== null &&
		!calories.missing
	)
		status.food = {
			text: `${calories.estimated ? 'about ' : ''}${fmt(calories.remaining)} kcal left`
		};
	else if (diary)
		status.food = {
			text: diary.entries.length ? `${diary.entries.length} logged` : 'none logged'
		};

	if (money) status.money = { text: money.known ? money.toAssign : money.word.toLowerCase() };

	let nextStep: { leadId: string; text: string; dueOn: string; time: string | null } | null = null;
	if (career) {
		const next = career.stages
			.flatMap((s) => s.leads)
			.filter((l) => l.nextStep && l.dueInDays !== null && l.dueInDays <= 0)
			.sort(
				(a, b) =>
					(a.dueInDays ?? 0) - (b.dueInDays ?? 0) ||
					(a.nextStep?.time ?? '99').localeCompare(b.nextStep?.time ?? '99')
			)[0];
		if (next?.nextStep) nextStep = { leadId: next.id, ...next.nextStep };
		const today = career.counts.dueToday;
		const timed = career.stages
			.flatMap((s) => s.leads)
			.flatMap((l) => (l.dueInDays === 0 && l.nextStep?.time ? [l.nextStep.time] : []))
			.sort()[0];
		// The badge is on every screen, so it counts what is for today. Older ones wait in Career.
		if (timed) status.career = { text: timed, hot: true, badge: today };
		else if (today) status.career = { text: `${today} today`, badge: today };
		else if (career.counts.overdue)
			status.career = { text: `${career.counts.overdue} from earlier` };
		else status.career = { text: career.counts.active ? `${career.counts.active} open` : 'clear' };
	}

	const glance = readGlance({
		agenda,
		fitness,
		calories,
		numbersOff,
		sinceWaking: !!diary?.whileUp,
		weights,
		money,
		trainingDays: !!plan?.preferredDays.length
	});

	return {
		agenda,
		/** "What happened?" (null when the schedule is unavailable). */
		expected,
		/** Foods the owner often has around this hour and hasn't had yet. */
		usual: (again ?? []).filter((food) => food.usualNow).slice(0, 3),
		status,
		/** What the area buttons act on: the workout in progress, and Career's next step that's due. */
		primary: {
			workout: fitness?.active ?? null,
			careerStep: nextStep
		},
		glance,
		/** Career steps from earlier days: the schedule lists only the day's own. */
		overdueSteps: career?.counts.overdue ?? 0,
		clock: {
			date: dayName(day),
			time: agenda?.clock ?? null,
			/** For the workout's timer until the page's own clock runs. */
			now: Date.now()
		}
	};
}
