/**
 * The app shell's read model: Today's line (from `/v1/schedule/day`), what each area's primary
 * button acts on
 * and one live status per area pill. Every status comes from a real read; a source that is
 * unreachable leaves its pill without a status instead of guessing. A source whose answer breaks
 * its contract fails the shell (502): drift is never shown as "unknown".
 */
import type { RequestEvent } from '@sveltejs/kit';
import { Duration, Effect } from 'effect';
import { gateKey, gateWord } from '#lib/money/labels.js';
import { money as amount } from '#lib/money.js';
import type { TabId } from '#lib/workspaces.js';
import { readAgenda, readExpected, type Agenda } from './agenda.js';
import { readWeights, type Weights } from './body.js';
import { readSummary } from './career.js';
import { whenAvailable } from './effect/errors.js';
import { runLoad } from './effect/sveltekit.js';
import { budgetRead, moneyStatus } from './money/api.js';
import { MonthPlan } from './money/contracts.js';
import { readDiary, today } from './nutrition.js';
import { daySummary, readPlan, type DaySummary } from './plan.js';

/** A tab's live status (desktop sidebar meta) and its phone badge, both from real reads. */
export type RailStatus = { text: string; hot?: boolean; badge?: number };

const weekday = ['sun', 'mon', 'tue', 'wed', 'thu', 'fri', 'sat'];
const dayLabel = (id: string) => id.charAt(0).toUpperCase() + id.slice(1);

/** Next preferred training day after today, e.g. "Sat"; null when the plan names none. */
function nextTrainingDay(preferred: readonly string[], now: Date) {
	for (let ahead = 1; ahead <= 7; ahead++) {
		const id = weekday[(now.getDay() + ahead) % 7];
		if (preferred.includes(id)) return dayLabel(id);
	}
	return null;
}

const blockFor = (agenda: Agenda | null, areas: string[]) =>
	agenda?.blocks.find((b) => areas.includes(b.area)) ?? null;

/**
 * One "At a glance" card. `value` is a number to show with `unit`, or words when the number is
 * unknown (never a zero). `hot` marks something that needs a decision soon.
 */
export type Glance = {
	id: 'energy' | 'weight' | 'workout' | 'dinner' | 'money';
	label: string;
	value: string;
	unit?: string;
	note: string;
	href: string;
	hot?: boolean;
	known: boolean;
};

/** This month's Ready to assign, or the word for why there is none. */
type MoneyNow = { value: string; known: boolean };

/**
 * Asks the budget, which is another server: every page waits for the shell, so after a second and a
 * half it goes on without the figure.
 */
const readMoney = Effect.gen(function* () {
	const read = yield* whenAvailable(budgetRead('months/current', MonthPlan));
	if (read?.kind === 'live')
		return {
			value: amount(read.data.readyToAssignMilliunits, { currency: read.data.currencyCode }),
			known: true
		} as MoneyNow;
	if (read?.kind !== 'unavailable') return null;
	// The read can't tell a sign-in that ran out from a budget that was never set up; the status can.
	const status =
		read.status === 'reauthRequired' || read.status === 'notConnected'
			? yield* whenAvailable(moneyStatus())
			: null;
	const key = gateKey({ status: read.status, configured: status?.configured ?? true });
	return { value: gateWord[key] ?? 'Not connected', known: false } as MoneyNow;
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
		| { target: number | null; known: number | null; missing: number; remaining: number | null }
		| undefined;
	weights: Weights | null;
	money: MoneyNow | null;
}): Glance[] {
	const { agenda, fitness, calories, weights, money } = input;
	const cards: Glance[] = [];

	if (calories && calories.target !== null && calories.remaining !== null && !calories.missing)
		cards.push({
			id: 'energy',
			label: 'Energy left',
			value: fmt(calories.remaining),
			unit: 'kcal',
			note: `of ${fmt(calories.target)} · ${fmt(calories.known ?? 0)} eaten`,
			href: '/food',
			known: true
		});
	else
		cards.push({
			id: 'energy',
			label: 'Energy left',
			value: calories?.target == null ? 'No target' : 'Unknown',
			note: calories?.target == null ? 'Set one in Goals' : 'Some entries have no energy',
			href: calories?.target == null ? '/goals/targets' : '/food',
			known: false
		});

	const latest = weights?.trend.latest ?? null;
	const tenth = (n: number) =>
		n.toLocaleString('en-US', { minimumFractionDigits: 1, maximumFractionDigits: 1 });
	cards.push(
		latest
			? {
					id: 'weight',
					label: 'Weight',
					value: tenth(latest.weightLb),
					unit: 'lb',
					note:
						weights?.trend.avg7dLb != null
							? `7-day avg ${tenth(weights.trend.avg7dLb)}`
							: 'One reading so far',
					href: '/train/body',
					known: true
				}
			: {
					id: 'weight',
					label: 'Weight',
					value: weights ? 'Not logged' : 'Unknown',
					note: 'Log on Train · Body',
					href: '/train/body',
					known: false
				}
	);

	const workout = blockFor(agenda, ['fitness']);
	if (fitness?.activeSessionId)
		cards.push({
			id: 'workout',
			label: 'Workout',
			value: 'Live',
			note: 'Back to your session',
			href: '/train/workout',
			hot: true,
			known: true
		});
	else if (fitness?.finishedSessions.length)
		cards.push({
			id: 'workout',
			label: 'Workout',
			value: 'Done',
			note: `${fitness.setsLogged} ${fitness.setsLogged === 1 ? 'set' : 'sets'} logged`,
			href: '/train/history',
			known: true
		});
	else if (workout)
		cards.push({
			id: 'workout',
			label: 'Workout',
			value: workout.start,
			note: workout.title,
			href: '/train',
			known: true
		});
	else
		cards.push({
			id: 'workout',
			label: 'Workout',
			value: 'Rest day',
			note: 'Nothing planned today',
			href: '/train',
			known: false
		});

	// TODO(server): no dinner-plan state; the schedule's dinner block is all there is.
	const dinner = blockFor(agenda, ['cooking', 'kitchen']);
	cards.push({
		id: 'dinner',
		label: 'Dinner',
		value: 'Not planned',
		note:
			dinner && /^\d/.test(dinner.start) ? `Decide by ${dinner.start}` : 'Pick from what is here',
		href: '/food/cook',
		hot: !!dinner && dinner.state !== 'past',
		known: false
	});

	cards.push({
		id: 'money',
		label: 'Money',
		value: money?.value ?? 'Unknown',
		note: money?.known ? 'to assign' : money ? 'Your budget' : "Your budget didn't answer",
		href: '/money',
		known: !!money?.known
	});

	return cards;
}

export async function readShell(event: Pick<RequestEvent, 'fetch' | 'request'>) {
	const day = today();
	const now = new Date();
	// Each source is optional (its pill goes quiet); a contract mismatch fails the shell.
	const [agenda, diary, weights, plan, fitness, career, expected, money] = await runLoad(
		event,
		Effect.all(
			[
				whenAvailable(readAgenda),
				whenAvailable(readDiary(day)),
				whenAvailable(readWeights(30)),
				whenAvailable(readPlan),
				whenAvailable(daySummary(day)),
				whenAvailable(readSummary(day)),
				whenAvailable(readExpected),
				readMoney
			],
			{ concurrency: 'unbounded' }
		)
	);

	const status: Partial<Record<TabId, RailStatus>> = {};
	if (agenda) status.today = { text: `${agenda.remaining} ahead` };

	if (fitness?.activeSessionId) status.train = { text: 'live', hot: true };
	else if (fitness?.finishedSessions.length)
		status.train = {
			text: `done · ${fitness.setsLogged} ${fitness.setsLogged === 1 ? 'set' : 'sets'}`
		};
	else {
		const block = blockFor(agenda, ['fitness']);
		const next = plan ? nextTrainingDay(plan.preferredDays, now) : null;
		if (block) status.train = { text: /^\d/.test(block.start) ? block.start : 'today' };
		else if (next) status.train = { text: next };
	}

	// Energy left only when there is a target and every entry's energy is known.
	const calories = diary?.nutrients.find((n) => n.label === 'Calories');
	if (calories && calories.target !== null && calories.remaining !== null && !calories.missing)
		status.food = {
			text: `${new Intl.NumberFormat('en-US').format(Math.round(calories.remaining))} kcal left`
		};
	else if (diary)
		status.food = {
			text: diary.entries.length ? `${diary.entries.length} logged` : 'none logged'
		};

	if (money) status.money = { text: money.known ? money.value : money.value.toLowerCase() };

	let nextStep: { leadId: string; text: string; dueOn: string; time: string | null } | null = null;
	if (career) {
		const next = career.stages
			.flatMap((s) => s.leads)
			.filter((l) => l.nextStep && l.dueInDays !== null && l.dueInDays <= 0)
			.sort((a, b) => (a.nextStep?.time ?? '99').localeCompare(b.nextStep?.time ?? '99'))[0];
		if (next?.nextStep) nextStep = { leadId: next.id, ...next.nextStep };
		const due = career.counts.dueToday + career.counts.overdue;
		if (next?.nextStep?.time)
			status.career = { text: next.nextStep.time, hot: true, badge: due || undefined };
		else if (career.counts.overdue)
			status.career = { text: `${career.counts.overdue} overdue`, hot: true, badge: due };
		else if (career.counts.dueToday)
			status.career = { text: `${career.counts.dueToday} today`, badge: due };
		else status.career = { text: career.counts.active ? `${career.counts.active} open` : 'clear' };
	}

	const glance = readGlance({ agenda, fitness, calories, weights, money });

	return {
		agenda,
		/** "What happened?" (null when the schedule is unavailable). */
		expected,
		status,
		/** What the area buttons act on: the workout in progress, and Career's next step that's due. */
		primary: {
			workout: fitness?.activeSessionId ?? null,
			careerStep: nextStep
		},
		glance,
		sample: !!agenda?.blocks.some((b) => b.sample),
		clock: {
			date: new Intl.DateTimeFormat('en-US', {
				weekday: 'long',
				month: 'short',
				day: 'numeric'
			}).format(now),
			time: agenda?.clock ?? null
		}
	};
}
