<script lang="ts">
	/**
	 * Train · Health · For a doctor's visit: what consumer devices measured in a chosen period, with
	 * dates, sources and gaps, and the owner's questions and notes. It is printed or saved as a PDF
	 * by the browser, so nothing leaves the owner's own server.
	 */
	import { enhance, type SubmitFunction } from '$app/forms';
	import { Printer, X } from '@lucide/svelte';
	import { dayTime, fullDate, monthDay, plusDays } from '#lib/dates.js';
	import { duration, healthKinds, type HealthNote } from '#lib/health.js';
	import DayChart from '#lib/health/DayChart.svelte';
	import DaysTable from '#lib/health/DaysTable.svelte';
	import HealthNotices from '#lib/health/HealthNotices.svelte';
	import { measures, recordedBy } from '#lib/health/measures.js';
	import { allWorkouts, byName, median, overTime, summary } from '#lib/health/report.js';
	import { once, postAction } from '#lib/ui/action.js';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const days = $derived(data.facts.days);
	const range = $derived(`${fullDate(data.from)} to ${fullDate(data.to)}`);
	const query = $derived(`from=${data.from}&to=${data.to}${data.eachWorkout ? '&workouts=1' : ''}${data.eachDay ? '&each=1' : ''}`);
	const presets = $derived(
		[
			{ label: '4 weeks', from: plusDays(data.today, -27) },
			{ label: '3 months', from: plusDays(data.today, -90) },
			{ label: '6 months', from: plusDays(data.today, -181) },
			{ label: 'A year', from: plusDays(data.today, -364) }
		].map((p) => ({ ...p, on: p.from === data.from && data.to === data.today }))
	);

	const rows = $derived(measures.map((measure) => ({ measure, ...summary(days, measure), by: recordedBy(data.facts, measure.kind) })));
	/** A kind the phone never sent isn't on its way. */
	const sent = (kind: string) => !data.mail || data.mail.received.some((r) => r.kind === kind);
	const recorded = $derived(rows.filter((row) => row.days || (row.waiting && sent(row.measure.kind))));
	const absent = $derived(rows.filter((row) => !recorded.includes(row)));
	const waiting = $derived(recorded.filter((row) => row.waiting > (data.to === data.today ? 1 : 0)));
	const charts = $derived(recorded.filter((row) => ['resting_heart_rate', 'sleep_analysis', 'step_count'].includes(row.measure.kind) && row.days > 1));

	const lb = (n: number) => `${n.toFixed(1)} lb`;
	const weights = $derived([...(data.weights ?? [])].sort((a, b) => Date.parse(a.at) - Date.parse(b.at)));
	const weighed = $derived(weights.map((w) => w.lb));
	const scales = $derived([...new Set(weights.map((w) => w.from ?? 'typed into Personal Coach'))].join(', '));

	const workouts = $derived(data.workouts ? allWorkouts(data.workouts.workouts, data.workouts.sessions) : null);
	const kinds = $derived(byName(workouts ?? []));
	/** The table over time leaves out what has no value in the whole period. */
	const columns = $derived(recorded.map((row) => row.measure));
	const time = $derived(overTime(data, days, data.weights, workouts, columns));

	const questions = $derived(data.notes?.filter((n) => n.kind === 'question') ?? []);
	const notes = $derived(data.notes?.filter((n) => n.kind === 'note' && n.day >= data.from && n.day <= data.to) ?? []);
	const otherNotes = $derived((data.notes?.length ?? 0) - questions.length - notes.length);

	const typed = $derived(form && 'typed' in form ? form.typed : null);
	const message = $derived(form && 'message' in form ? form.message : null);
	const add: SubmitFunction =
		() =>
		async ({ result, update }) => {
			await update({ reset: result.type === 'success' });
			if (result.type === 'success') showToast(result.data?.added === 'note' ? 'Note added.' : 'Question added.');
		};
	const remove =
		(note: HealthNote): SubmitFunction =>
		() =>
		async ({ result }) => {
			await refreshQuietly('coach:health');
			if (result.type !== 'success' && data.notes?.some((n) => n.id === note.id)) return showToast("Couldn't remove it. Try again.");
			showToast(`${note.kind === 'note' ? 'Note' : 'Question'} removed.`, {
				label: 'Undo',
				run: async () => {
					await postAction('?/restore', { id: note.id });
					await refreshQuietly('coach:health');
					if (!data.notes?.some((n) => n.id === note.id)) showToast("Couldn't bring it back. Try again.");
				}
			});
		};
</script>

<svelte:head><title>Health summary, {range}</title></svelte:head>

{#snippet noteList(list: readonly HealthNote[], dated: boolean)}
	<ul class="notes">
		{#each list as note (note.id)}
			<li>
				<p>{#if dated}<b class="pc-num">{fullDate(note.day)}:</b>{' '}{/if}<span class="text">{note.text}</span></p>
				<form class="no-print" method="POST" action="?/remove&{query}" use:enhance={once(remove(note))}>
					<input type="hidden" name="id" value={note.id} />
					<button class="pc-iconbtn" aria-label="Remove: {note.text.slice(0, 60)}"><X size={16} aria-hidden="true" /></button>
				</form>
			</li>
		{/each}
	</ul>
{/snippet}

<div class="page doctor">
	<PageHeader title="For a doctor's visit" back={{ href: '/train/health', label: 'Health' }} />

	<div class="no-print">
		{#if data.mail}<HealthNotices mail={data.mail} now={data.now} />{/if}
		<section class="pc-card stack" aria-labelledby="period-h">
			<h2 class="pc-headline" id="period-h">What to show</h2>
			<div class="pc-chips">
				{#each presets as p (p.label)}
					<a class="pc-chip" href="?from={p.from}&to={data.today}{data.eachWorkout ? '&workouts=1' : ''}{data.eachDay ? '&each=1' : ''}" data-sveltekit-noscroll aria-current={p.on ? 'true' : undefined}>{p.label}</a>
				{/each}
			</div>
			<form class="stack" method="GET" data-sveltekit-noscroll data-sveltekit-keepfocus>
				<div class="pc-fields">
					<label class="pc-field"><span>From</span><input type="date" name="from" defaultValue={data.from} max={data.today} required /></label>
					<label class="pc-field"><span>To</span><input type="date" name="to" defaultValue={data.to} max={data.today} required /></label>
				</div>
				<label class="choice"><input class="pc-check" type="checkbox" name="workouts" value="1" defaultChecked={data.eachWorkout} />List every workout</label>
				<label class="choice"><input class="pc-check" type="checkbox" name="each" value="1" defaultChecked={data.eachDay} />Add a table with every day</label>
				{#if data.problem}<p class="pc-error" role="alert">{data.problem} Showing the last three months.</p>{/if}
				<div class="buttons">
					<button class="pc-btn">Show</button>
					<button type="button" class="pc-btn pc-btn--primary print" onclick={() => window.print()}><Printer size={18} aria-hidden="true" />Print or save as PDF</button>
				</div>
			</form>
			<noscript><p class="pc-callout">To print or save a PDF, use your browser's print command.</p></noscript>
			<p class="pc-callout">Nothing is sent anywhere. You decide who gets the paper or the PDF.</p>
		</section>
	</div>

	<article class="pc-card paper" aria-labelledby="paper-h">
		<header>
			<h2 class="pc-title" id="paper-h">Health summary</h2>
			<p class="range">{range} ({days.length} {days.length === 1 ? 'day' : 'days'})</p>
			<dl class="who only-print">
				<div><dt>Name</dt><dd></dd></div>
				<div><dt>Date of birth</dt><dd></dd></div>
			</dl>
			<p class="plain">
				These numbers were recorded by consumer devices and apps such as a watch, a phone and a scale, not by medical equipment. They are
				measurements only, not a diagnosis. “Middle” is the median: half of the days were lower and half higher.
			</p>
			{#if waiting.length}
				<p class="plain warn">
					<b>Not complete yet:</b> on {dayTime(data.now)}, some days hadn't fully arrived from the phone. Days left out so far: {waiting
						.map((row) => `${row.measure.title.toLowerCase()} ${row.waiting}`)
						.join(', ')}.
				</p>
			{/if}
		</header>

		<section id="notes" aria-labelledby="notes-h">
			<h3 id="notes-h">Questions and notes</h3>
			{#if !data.notes}
				<p>Your questions and notes didn't load.</p>
			{:else}
				{#if questions.length}<h4>Questions</h4>{@render noteList(questions, false)}{/if}
				{#if notes.length}<h4>Notes from this period</h4>{@render noteList(notes, true)}{/if}
				{#if !questions.length && !notes.length}<p class="no-print quiet">None yet. What you add here is printed at the top.</p><p class="only-print">None.</p>{/if}
				{#if otherNotes}<p class="no-print quiet">{otherNotes} {otherNotes === 1 ? 'note is' : 'notes are'} from days outside this period.</p>{/if}
			{/if}
			<form class="stack no-print add" method="POST" action="?/add&{query}" use:enhance={once(add)}>
				<input type="hidden" name="requestId" value={data.requestId} />
				<div class="pc-seg" role="radiogroup" aria-label="What to add">
					<label><input type="radio" name="kind" value="question" defaultChecked={typed?.kind !== 'note'} />Question</label>
					<label><input type="radio" name="kind" value="note" defaultChecked={typed?.kind === 'note'} />Note</label>
				</div>
				<label class="pc-labelled"><span>What you want to ask or tell</span><textarea class="pc-input" name="text" rows="3" maxlength="1000" required defaultValue={typed?.text ?? ''}></textarea></label>
				<label class="pc-field when"><span>Day it's about</span><input type="date" name="day" max={data.today} defaultValue={typed?.day || data.today} /></label>
				{#if message}<p class="pc-error" role="alert">{message}</p>{/if}
				<button class="pc-btn">Add</button>
			</form>
		</section>

		<section aria-labelledby="sum-h">
			<h3 id="sum-h">Summary</h3>
			<ul class="summary">
				<li>
					<h4>Weight</h4>
					{#if !data.weights}
						<p>Didn't load, so it's missing here.</p>
					{:else if weights.length}
						{@const first = weights[0]}
						{@const last = weights.at(-1)!}
						<p class="main pc-num">{lb(last.lb)} on {fullDate(last.at)}</p>
						{#if weights.length > 1}<p class="pc-num">First {lb(first.lb)} on {fullDate(first.at)}. Lowest {lb(Math.min(...weighed))}, middle {lb(median(weighed)!)}, highest {lb(Math.max(...weighed))}.</p>{/if}
						<p class="src">{weights.length} {weights.length === 1 ? 'reading' : 'readings'}. Source: {scales}.</p>
					{:else}
						<p>No readings in this period.</p>
					{/if}
				</li>
				{#each recorded as row (row.measure.kind)}
					{@const text = row.measure.text}
					<li>
						<h4>{row.measure.title}{row.measure.kind === 'heart_rate_variability' ? ' (SDNN)' : row.measure.kind === 'sleep_analysis' ? ' per night' : ' per day'}</h4>
						{#if row.middle !== null}
							<p class="main pc-num">Middle {text(row.middle)}</p>
							<p class="pc-num">Lowest {text(row.lowest!)}, highest {text(row.highest!)}</p>
						{:else}
							<p>No whole day has arrived yet.</p>
						{/if}
						<p class="src">
							{row.days} of {row.of} {row.measure.kind === 'sleep_analysis' ? 'nights' : 'days'}{row.measure.kind === 'apple_exercise_time' ? '; the others had no exercise or no data, which Apple Health doesn\'t tell apart' : ''}.
							{#if row.gap && row.measure.kind !== 'apple_exercise_time'}Longest gap: {row.gap.days} days, {fullDate(row.gap.from)} to {fullDate(row.gap.to)}.{/if}
							{#if row.by}Source: {row.by}.{/if}
						</p>
					</li>
				{/each}
			</ul>
			{#if absent.length}<p class="quiet">Nothing recorded in this period: {absent.map((row) => row.measure.title.toLowerCase()).join(', ')}.</p>{/if}
		</section>

		{#if charts.length}
			<section aria-labelledby="charts-h">
				<h3 id="charts-h">Day by day</h3>
				<div class="charts">
					{#each charts as row (row.measure.kind)}
						<figure>
							<figcaption>{row.measure.title}, <span class="pc-num">{row.measure.text(row.lowest!)} to {row.measure.text(row.highest!)}</span></figcaption>
							<DayChart {days} measure={row.measure} />
						</figure>
					{/each}
				</div>
				<p class="quiet">Each day has its place. A gap is a day without data; a pale one hadn't fully arrived.</p>
			</section>
		{/if}

		<section aria-labelledby="time-h">
			<h3 id="time-h">{time.months ? 'Month by month' : 'Week by week'}</h3>
			<!-- svelte-ignore a11y_no_noninteractive_tabindex (a wide table scrolls by keyboard too) -->
			<div class="scroll" role="region" aria-labelledby="time-h" tabindex="0">
				<table class="pc-num">
					<thead>
						<tr>
							<th scope="col">Days</th><th scope="col">Weight</th>
							{#each columns as measure (measure.kind)}<th scope="col">{measure.title}</th>{/each}
							<th scope="col">Workouts</th>
						</tr>
					</thead>
					<tbody>
						{#each time.rows as row (row.from)}
							<tr>
								<th scope="row">{monthDay(row.from)} to {monthDay(row.to)}{row.to.startsWith(data.to.slice(0, 4)) ? '' : `, ${row.to.slice(0, 4)}`}</th>
								<td>{#if row.weight.middle !== null}{lb(row.weight.middle)}<small>{row.weight.count} {row.weight.count === 1 ? 'reading' : 'readings'}</small>{:else}<span aria-hidden="true">–</span><span class="pc-sr">no data</span>{/if}</td>
								{#each row.values as value, i (columns[i].kind)}
									<td>{#if value.middle !== null}{columns[i].text(value.middle)}<small>{value.days} of {value.of}</small>{:else if value.waiting}<small>not here yet</small>{:else}<span aria-hidden="true">–</span><span class="pc-sr">no data</span>{/if}</td>
								{/each}
								<td>{#if !row.workouts}<small>didn't load</small>{:else if row.workouts.count}{row.workouts.count}<small>{duration(row.workouts.minutes)}</small>{:else}<span aria-hidden="true">–</span><span class="pc-sr">none recorded</span>{/if}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
			<p class="quiet">Middle values, with the number of days they are from. Weeks start on Monday.</p>
		</section>

		<section aria-labelledby="work-h">
			<h3 id="work-h">{healthKinds.workout}</h3>
			{#if !workouts}
				<p>Workouts didn't load, so they're missing here.</p>
			{:else if workouts.length}
				<ul class="plainlist pc-num">
					{#each kinds as kind (kind.name)}
						<li><b>{kind.name}:</b> {kind.count} {kind.count === 1 ? 'time' : 'times'}, {duration(kind.minutes)} in all{kind.middleBpm === null ? '; heart rate not measured' : `; average heart rate, middle ${Math.round(kind.middleBpm)} bpm`}{kind.highestBpm === null ? '' : `, highest ${kind.highestBpm} bpm`}</li>
					{/each}
				</ul>
				{#if data.eachWorkout}
					<h4>Every workout</h4>
					<ul class="plainlist pc-num">
						{#each workouts as w (w.id)}
							<li>{dayTime(w.startedAt)}: {w.name}, {w.minutes < 1 ? 'under 1 min' : duration(w.minutes)}{w.avgBpm === null ? '' : `, ${w.avgBpm} bpm average`}{w.maxBpm === null ? '' : `, ${w.maxBpm} highest`} ({w.from})</li>
						{/each}
					</ul>
				{/if}
			{:else}
				<p>None recorded in this period.</p>
			{/if}
		</section>

		{#if data.eachDay}
			<section aria-labelledby="each-h">
				<h3 id="each-h">Every day</h3>
				<DaysTable {days} today={data.today} label="Every day" />
			</section>
		{/if}

		<footer class="quiet">
			Made with Personal Coach on {dayTime(data.now)} from Apple Health data and entries by hand. Where a watch and a phone recorded the same
			steps or sleep, one of them counts. Days run from midnight to midnight, local time. Today counts only once it's over.
		</footer>
	</article>
</div>

<style>
	.doctor {
		max-width: 60rem;
	}
	.stack {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.choice {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--tap);
		font-size: 15px;
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	@media (scripting: none) {
		.print {
			display: none;
		}
	}
	.paper {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-6);
		margin-top: var(--space-4);
		font-size: 14px;
		line-height: 20px;
		overflow-wrap: anywhere;
	}
	.range {
		margin-top: var(--space-1);
		font-size: 16px;
		line-height: 22px;
		font-weight: 600;
	}
	.plain {
		max-width: 44rem;
		margin-top: var(--space-2);
		color: var(--ink-2);
	}
	.warn {
		color: var(--ink);
	}
	h3 {
		margin-bottom: var(--space-2);
		font-size: 18px;
		line-height: 24px;
	}
	h4 {
		margin: 0;
		font-size: 14px;
		line-height: 20px;
		font-weight: 600;
	}
	.quiet,
	.src,
	small {
		color: var(--ink-3);
		font-size: 12px;
		line-height: 16px;
	}
	.quiet {
		margin-top: var(--space-2);
	}
	small {
		display: block;
	}
	.only-print {
		display: none;
	}
	.notes li {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.notes p {
		padding: 12px 0;
	}
	.notes + h4 {
		margin-top: var(--space-2);
	}
	.text {
		white-space: pre-line;
	}
	.add {
		max-width: 30rem;
		margin-top: var(--space-4);
	}
	/* A question belongs to no day. */
	.add:has(input[value='question']:checked) .when {
		display: none;
	}
	.add .pc-btn {
		justify-self: start;
	}
	.summary {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 16rem), 1fr));
		gap: var(--space-4) var(--space-6);
	}
	.main {
		font-size: 16px;
		line-height: 22px;
		font-weight: 600;
	}
	.src {
		margin-top: 2px;
	}
	.charts {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 16rem), 1fr));
		gap: var(--space-4) var(--space-6);
	}
	figcaption {
		font-weight: 600;
	}
	.scroll {
		position: relative;
		overflow-x: auto;
	}
	table {
		width: 100%;
		border-collapse: collapse;
		font-size: 13px;
		line-height: 18px;
		overflow-wrap: normal;
	}
	:is(th, td) {
		padding: 6px 12px 6px 0;
		border-top: 1px solid var(--hairline);
		text-align: left;
		vertical-align: top;
	}
	:is(tbody th, td) {
		white-space: nowrap;
	}
	thead th {
		border-top: 0;
		color: var(--ink-3);
		font-size: 12px;
	}
	.plainlist {
		display: grid;
		gap: var(--space-1);
	}
	.plainlist + h4 {
		margin-top: var(--space-3);
	}
	@media print {
		.paper {
			gap: 14pt;
			margin: 0;
			padding: 0;
			font-size: 10pt;
			line-height: 1.35;
		}
		.doctor > :global(.pc-head) {
			display: none;
		}
		.only-print {
			display: block;
		}
		.who {
			display: flex;
			gap: 24pt;
			margin-top: 10pt;
		}
		.who > div {
			display: flex;
			flex: 1;
			gap: 6pt;
		}
		.who dd {
			flex: 1;
			border-bottom: 1px solid #000;
		}
		.summary {
			grid-template-columns: repeat(2, minmax(0, 1fr));
			gap: 8pt 20pt;
		}
		.charts {
			grid-template-columns: repeat(3, minmax(0, 1fr));
		}
		.notes p {
			padding: 2pt 0;
		}
		.scroll {
			overflow: visible;
		}
		table {
			font-size: 8pt;
			line-height: 1.3;
		}
		:is(th, td) {
			padding: 2pt 5pt 2pt 0;
		}
		:is(thead th, small) {
			font-size: 7pt;
			line-height: 1.3;
		}
		footer {
			break-before: avoid;
		}
		thead {
			display: table-header-group;
		}
		:is(h3, h4) {
			break-after: avoid;
		}
		:is(tr, figure, .summary li, .notes li) {
			break-inside: avoid;
		}
	}
</style>
