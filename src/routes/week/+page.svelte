<script lang="ts">
	import { ChevronLeft, ChevronRight } from '@lucide/svelte';
	import { enhance, type SubmitFunction } from '$app/forms';
	import { clockTime, dayLabel, isoDay, plusDays, weekdayName } from '#lib/dates.js';
	import { besideSessions, measures } from '#lib/health.js';
	import { actionHref, splitTitle } from '#lib/schedule/DayLine.svelte';
	import { once, postAction, problemText } from '#lib/ui/action.js';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { closeSheet } from '#lib/ui/sheet.svelte.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { areaMeta } from '#lib/workspaces.js';
	import type { PageProps } from './$types.js';

	/**
	 * A week of the schedule. Days gone by show what was logged on them, or say nothing was. A
	 * planned workout nothing was logged for says so, and is logged or taken off from here. Seven
	 * columns when the window has room, a list of days otherwise.
	 */
	let { data, form }: PageProps = $props();
	const week = $derived(data.week);

	const utc = (day: string) => new Date(`${day}T00:00:00Z`);
	const md = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', timeZone: 'UTC' });
	const weekday = new Intl.DateTimeFormat('en-US', { weekday: 'short', timeZone: 'UTC' });
	const fmt = (n: number) => new Intl.NumberFormat('en-US').format(Math.round(n));
	// The year goes without saying only while it is this one.
	const year = (day: string) => (day.slice(0, 4) === week.today.slice(0, 4) ? '' : `, ${day.slice(0, 4)}`);
	const range = $derived(
		`${md.format(utc(week.start))}${year(week.start) === year(week.end) ? '' : year(week.start)} – ${md.format(utc(week.end))}${year(week.end)}`
	);
	const failed = $derived([...new Set(week.days.flatMap((d) => d.failedSources))]);
	const isThisWeek = $derived(week.days.some((d) => d.isToday));

	type Row = {
		key: string;
		time: string;
		area: string;
		title: string;
		detail: string | null;
		note: string | null;
		done: boolean;
		/** A workout that isn't finished yet. */
		open?: boolean;
		sample: boolean;
		href?: string;
	};
	type Day = (typeof week.days)[number];
	type Workout = NonNullable<(typeof data.trained)[string]>[number];
	const isOpen = (w: Workout) => !('finishedAt' in w);
	const trainedRow = (w: Workout): Row => ({
		key: w.id,
		time: w.loggedAt ? '' : clockTime(w.startedAt),
		area: 'Train',
		title: w.title,
		detail: `${w.sets} ${w.sets === 1 ? 'set' : 'sets'}${isOpen(w) ? ' so far' : ''}`,
		// Done after midnight, before sleep. It stays on the day it was done.
		note: w.ofEveningBefore ? `${weekdayName(plusDays(isoDay(w.startedAt), -1))}'s workout` : null,
		done: !isOpen(w),
		open: isOpen(w),
		sample: false,
		href: isOpen(w) ? `/train/workout?session=${w.id}` : `/train/history?session=${w.id}`
	});
	/** The plan's block that this open workout is: the day's own, or the one of the evening before. */
	const isBlockOf = (block: Day['blocks'][number], workouts: readonly Workout[]) =>
		block.source === 'fitness' && workouts.some((w) => isOpen(w) && w.ofEveningBefore === block.id.endsWith(':late-workout'));
	/** The day's blocks, with the workout done in place of the one planned. */
	function planned(day: Day): Row[] {
		const trained = data.trained[day.date] ?? [];
		const rows = day.blocks.filter((block) => !(trained.length && block.done && block.source === 'fitness') && !isBlockOf(block, trained)).map(row);
		if (!trained.length) return rows;
		const at = (r: Row) => (/^\d/.test(r.time) ? r.time : '');
		return [...rows, ...trained.map(trainedRow)].sort((a, b) => at(a).localeCompare(at(b)));
	}
	const row = (block: Day['blocks'][number]): Row => {
			const text = splitTitle(block.title, block.area);
			return {
				key: block.id,
				time: block.start,
				area: areaMeta(block.area).label,
				title: text.title,
				detail: text.detail,
				note: block.reason,
				done: block.done,
				sample: block.sample,
				href: block.action ? actionHref(block.action.href) : undefined
			};
	};
	const sheetOf = (day: string) => `not-logged-${day}`;
	/** What the plan's workout of a day gone by adds to what was logged on it. */
	function leftOver(day: Day, workouts: readonly Workout[], trained: boolean): Row[] {
		return day.blocks
			.filter((block) => block.source === 'fitness' && !isBlockOf(block, workouts))
			.flatMap((block): Row[] => {
				if (block.state === 'unlogged')
					return [{ ...row(block), time: '', detail: 'Not logged', href: `#${sheetOf(day.date)}` }];
				// The evening isn't over: after midnight, before sleep. Else checked off by hand.
				if (!block.done) return [{ ...row(block), time: '', detail: 'Still open' }];
				return trained ? [] : [{ ...row(block), time: '' }];
			});
	}
	/** Of the whole week: after a trip, Apple Health's copy can be on the day before or after. */
	const sessions = $derived(Object.values(data.logged).flatMap((log) => log?.workouts ?? []));
	function logged(day: Day): Row[] {
		const log = data.logged[day.date];
		const rows: Row[] = (log?.workouts ?? []).map(trainedRow);
		for (const w of besideSessions(log?.health ?? [], sessions).alone)
			rows.push({
				key: w.id,
				time: clockTime(w.startedAt),
				area: 'Train',
				title: w.activity,
				detail: measures(w),
				note: 'Apple Health',
				done: true,
				sample: false,
				href: '/train/history'
			});
		rows.sort((a, b) => a.time.localeCompare(b.time));
		if (log) rows.push(...leftOver(day, log.workouts, rows.length > 0));
		if (log && log.weightLb !== null)
			rows.push({
				key: `${day.date}-weight`,
				time: '',
				area: 'Body',
				title: `${log.weightLb.toFixed(1)} lb`,
				detail: null,
				note: null,
				done: true,
				sample: false,
				href: '/train/body'
			});
		if (log?.foods)
			rows.push({
				key: `${day.date}-food`,
				time: '',
				area: 'Food',
				title: `${log.foods} ${log.foods === 1 ? 'food' : 'foods'} logged`,
				detail: log.kcal === null ? null : `${log.kcalPartial ? '≥ ' : ''}${fmt(log.kcal)} kcal`,
				note: null,
				done: true,
				sample: false,
				href: `/food?day=${day.date}`
			});
		// Workouts and food above come from their own records; the rest are checked-off items.
		return [...rows, ...planned(day).filter((r) => r.done && r.area !== 'Train')];
	}
	const unlogged = $derived(
		week.days.filter((day) => data.logged[day.date] && day.blocks.some((block) => block.state === 'unlogged')).map((day) => day.date)
	);
	const actionUrl = (action: string) => `?/${action}&start=${week.start}`;

	const start: SubmitFunction = () => async ({ result, update }) => {
		if (result.type === 'redirect') await closeSheet();
		await update();
	};
	const skip =
		(day: string): SubmitFunction =>
		() =>
		async ({ result }) => {
			const fresh = await refreshQuietly('coach:agenda');
			if (result.type !== 'success') return showToast(problemText(result, fresh, "Couldn't save that. Try again."));
			await closeSheet();
			showToast(`No workout on ${dayLabel(day)}.`, {
				label: 'Undo',
				run: async () => {
					const undone = await postAction(actionUrl('unskip'), { day });
					const back = await refreshQuietly('coach:agenda');
					if (undone.type !== 'success') showToast(problemText(undone, back, "Couldn't undo that."));
				}
			});
		};
	/** Whether a day's workout was done after its midnight: then it is on the day after. */
	const doneLate = (day: string) => {
		const after = plusDays(day, 1);
		return [...(data.logged[after]?.workouts ?? []), ...(data.trained[after] ?? [])].some((w) => w.ofEveningBefore);
	};
	const days = $derived(
		week.days.map((day) => {
			const past = day.date < week.today;
			return { ...day, past, rows: past ? logged(day) : planned(day), unread: past && !data.logged[day.date] };
		})
	);
</script>

<svelte:head><title>Week · Personal Coach</title></svelte:head>

<div class="page week">
	<PageHeader title="Week" subtitle={range} back={{ href: '/', label: 'Today' }} />

	<nav class="pc-chips range" aria-label="Week">
		<a class="pc-chip" href="/week?start={plusDays(week.start, -7)}" data-sveltekit-noscroll><ChevronLeft size={16} aria-hidden="true" />Previous</a>
		{#if !isThisWeek}<a class="pc-chip" href="/week">This week</a>{/if}
		<a class="pc-chip" href="/week?start={plusDays(week.start, 7)}" data-sveltekit-noscroll>Next<ChevronRight size={16} aria-hidden="true" /></a>
	</nav>
	{#if failed.length}
		<p class="pc-section-note" role="status">Couldn't load {failed.join(', ')}. Showing other items.</p>
	{/if}

	{#if data.skipped && week.days.some((day) => day.date === data.skipped)}
		<form class="pc-card undo-row" method="POST" action={actionUrl('unskip')} role="status">
			<span>No workout on {dayLabel(data.skipped)}.</span>
			<input type="hidden" name="day" value={data.skipped} />
			<button class="pc-btn pc-btn--sm">Undo</button>
		</form>
	{/if}
	{#if form && 'message' in form && !unlogged.includes(form.day ?? '')}<p class="pc-error" role="alert">{form.message}</p>{/if}

	<div class="days">
		{#each days as day (day.date)}
			<section class="day" class:past={day.past} class:today={day.isToday} aria-labelledby="day-{day.date}">
				<h2 id="day-{day.date}">
					<span class="wd">{weekday.format(utc(day.date))}</span>
					<span class="pc-num">{md.format(utc(day.date))}</span>
					{#if day.isToday}<span class="now">Today</span>{/if}
				</h2>
				{#if day.rows.length}
					<ul class="pc-card is-flush pc-list">
						{#each day.rows as row (row.key)}
							<li>
								<svelte:element this={row.href ? 'a' : 'div'} class="pc-row" href={row.href}>
									<span class="time" class:all-day={!/^\d/.test(row.time)}>{row.time}</span>
									<span class="pc-row__body">
										<span class="pc-caption">{row.area}</span>
										<span class="pc-row__title">{row.title}</span>
										{#if row.detail}<span class="pc-row__sub">{row.detail}</span>{/if}
										{#if row.note}<span class="pc-row__meta">{row.note}</span>{/if}
										{#if row.open || row.sample || (row.done && !day.past)}
											<span class="pc-tags">
												{#if row.open}<span class="pc-pill pc-pill--soon">Open</span>{/if}
												{#if row.done && !day.past}<span class="pc-pill pc-pill--done">Done</span>{/if}
												{#if row.sample}<span class="pc-tag">Sample</span>{/if}
											</span>
										{/if}
									</span>
									{#if row.href?.startsWith('#')}<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />{/if}
								</svelte:element>
							</li>
						{/each}
					</ul>
				{:else}
					<p class="none">{day.unread ? "Didn't load" : doneLate(day.date) ? 'Workout after midnight' : day.past ? 'Nothing logged' : 'Nothing planned'}</p>
				{/if}
			</section>
		{/each}
	</div>
</div>

{#each unlogged as day (day)}
	{@const problem = form && 'message' in form && form.day === day ? form : null}
	<Sheet id={sheetOf(day)} title="Workout, {dayLabel(day)}" initiallyOpen={!!problem}>
		<p class="pc-callout ask">It was planned, and nothing is logged for it.</p>
		{#if problem}
			<p class="pc-error" role="alert">
				{problem.message}
				{#if problem.active}<a href="/train/workout?session={problem.active}">Open it</a>{/if}
			</p>
		{/if}
		<form method="POST" action={actionUrl('log')} use:enhance={once(start)}>
			<input type="hidden" name="day" value={day} />
			<input type="hidden" name="requestId" value={data.requestIds[day]} />
			<button class="pc-btn pc-btn--lg pc-btn--primary wide">Log it for that day</button>
		</form>
		<form method="POST" action={actionUrl('skip')} use:enhance={once(skip(day))}>
			<input type="hidden" name="day" value={day} />
			<button class="pc-btn pc-btn--lg wide">It didn't happen</button>
		</form>
	</Sheet>
{/each}

<style>
	.undo-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-3);
		padding-block: var(--space-2);
	}
	.ask {
		margin-bottom: var(--space-4);
	}
	.wide {
		width: 100%;
	}
	.range {
		margin-bottom: var(--space-5);
	}
	.day + .day {
		margin-top: var(--space-6);
	}
	h2 {
		display: flex;
		align-items: baseline;
		gap: var(--space-2);
		padding: 0 var(--space-1) var(--space-3);
		color: var(--ink-2);
		font-size: 15px;
		line-height: 22px;
		font-weight: 600;
	}
	.wd {
		color: var(--ink);
		font-size: 18px;
		font-weight: 700;
	}
	.now {
		margin-left: auto;
		color: var(--accent);
		font-size: 13px;
		font-weight: 700;
	}
	.pc-row {
		align-items: start;
	}
	.time {
		flex: none;
		width: 48px;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
		font-weight: 700;
		font-variant-numeric: tabular-nums;
	}
	.time.all-day {
		font-size: 12px;
	}
	.none {
		padding: 0 var(--space-1);
		color: var(--ink-3);
		font-size: 14px;
	}
	.today .pc-card {
		box-shadow:
			0 0 0 2px var(--ink),
			var(--shadow-card);
	}
	.past .pc-card {
		background: none;
		box-shadow: inset 0 0 0 1px var(--line);
	}
	.past :is(.wd, .pc-row__title) {
		color: var(--ink-2);
	}

	@media (min-width: 60rem) {
		.week {
			max-width: none;
		}
		.days {
			display: grid;
			grid-template-columns: repeat(3, minmax(0, 1fr));
			align-items: start;
			gap: var(--space-6) var(--space-4);
			margin-top: var(--space-4);
		}
		.day + .day {
			margin-top: 0;
		}
	}
	/* Room for the whole week: a column a day, today the widest. */
	@media (min-width: 78rem) {
		.days {
			display: flex;
			gap: var(--space-2);
		}
		.day {
			flex: 1 1 0;
			min-width: 0;
		}
		.day.today {
			flex-grow: 1.3;
		}
		h2 {
			flex-wrap: wrap;
			gap: 0 6px;
			min-height: 48px;
			align-content: start;
			font-size: 14px;
		}
		.wd {
			font-size: 16px;
		}
		.now {
			flex-basis: 100%;
			margin: 0;
		}
		.pc-row {
			flex-direction: column;
			gap: 2px;
			min-height: 0;
			padding: var(--space-3);
		}
		.time,
		.time.all-day {
			width: auto;
			font-size: 13px;
			line-height: 18px;
		}
		.time:empty,
		.pc-row :global(.pc-row__chev) {
			display: none;
		}
		.pc-row__body {
			width: 100%;
		}
		.pc-row__title {
			font-size: 14px;
			line-height: 19px;
			hyphens: auto;
		}
		.pc-row__sub {
			font-size: 13px;
			line-height: 18px;
		}
		.none {
			padding-top: var(--space-3);
			font-size: 13px;
		}
	}
</style>
