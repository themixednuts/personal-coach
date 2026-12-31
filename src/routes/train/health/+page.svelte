<script lang="ts">
	/**
	 * Train · Health: what the iPhone sends from Apple Health, day by day beside the owner's own
	 * usual range. No score and no diagnosis: only what was measured, and where nothing was.
	 */
	import { ChevronRight, Dumbbell, HeartPulse, Printer, Scale, Smartphone, Timer } from '@lucide/svelte';
	import { dayTime, fullDate, isoDay } from '#lib/dates.js';
	import DayChart from '#lib/health/DayChart.svelte';
	import DaysTable from '#lib/health/DaysTable.svelte';
	import HealthNotices from '#lib/health/HealthNotices.svelte';
	import { besideUsual, dayWords, gaps, gapWords, latest, measures, noUsualWords, recordedBy } from '#lib/health/measures.js';
	import { ago } from '#lib/money/labels.js';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	const { facts } = $derived(data);
	const spans: Record<number, string> = { 28: '4 weeks', 91: '3 months', 365: 'A year' };
	const received = $derived(data.mail?.received ?? []);
	const lastAt = $derived(received.map((r) => r.receivedAt).sort().at(-1));
	const at = (kind: string) => received.find((r) => r.kind === kind);
	/** The day a kind's data starts, when that is within the period. */
	const startOf = (kind: string) => {
		const oldest = at(kind)?.oldestAt;
		const day = oldest ? isoDay(oldest) : '';
		return day > facts.days[0].day ? day : null;
	};
	const sendAgain = $derived(received.some((r) => r.sendAgain));
	/** Kinds that never arrived have no card. */
	const shown = $derived(measures.filter((m) => at(m.kind) || facts.days.some((day) => m.value(day) !== null)));

	// The owner comes back from the app on the phone to see what it sent.
	$effect(() => {
		const check = () => {
			if (document.visibilityState === 'visible') void refreshQuietly('coach:health');
		};
		document.addEventListener('visibilitychange', check);
		return () => document.removeEventListener('visibilitychange', check);
	});
</script>

<svelte:head><title>Health · Train</title></svelte:head>

<div class="page health">
	{#if data.mail}<HealthNotices mail={data.mail} now={data.now} />{/if}
	{#if sendAgain}
		<a class="pc-card again" href="/more/health">
			<span><b>Some older data has to be sent once more.</b> Coach didn't keep it before an update. See the steps</span>
			<ChevronRight size={18} aria-hidden="true" />
		</a>
	{/if}

	{#if shown.length}
		<nav class="pc-seg" aria-label="Period">
			{#each data.periods as days (days)}
				<a href="?days={days}" data-sveltekit-noscroll aria-current={days === data.days ? 'true' : undefined}>{spans[days]}</a>
			{/each}
		</nav>

		<div class="cards">
			{#each shown as measure (measure.kind)}
				{@const { whole, soFar } = latest(facts.days, measure, data.today)}
				{@const usual = measure.usual ? facts.usual[measure.usual] : null}
				{@const by = recordedBy(facts, measure.kind)}
				{@const start = startOf(measure.kind)}
				{@const missing = gaps(facts.days, measure, data.today, start)}
				{@const day = whole ? facts.days.find((d) => d.day === whole.day) : null}
				<section class="pc-card" aria-labelledby="{measure.kind}-h">
					<h2 class="pc-headline" id="{measure.kind}-h">{measure.title}</h2>
					{#if whole}
						<p class="when pc-footnote">{dayWords(whole.day, data.today, measure.kind)}{measure.kind === 'heart_rate' ? ', average' : ''}</p>
						<p class="value pc-num">{measure.text(whole.value)}</p>
						{#if day?.heartRate && measure.kind === 'heart_rate'}
							<p class="pc-callout pc-num">{day.heartRate.lowest} lowest, {day.heartRate.highest} highest</p>
						{:else if usual}
							<p class="pc-callout">{besideUsual(whole.value, usual)}, <span class="pc-num">{measure.text(usual.low)} to {measure.text(usual.high)}</span></p>
						{:else if measure.usual}
							<p class="pc-callout">{noUsualWords(facts.days, measure)}</p>
						{/if}
						{#if day?.sleep && measure.kind === 'sleep_analysis'}
							<p class="pc-callout pc-num">
								{#if day.sleep.stages}{measure.text(day.sleep.stages.deepMin)} deep, {measure.text(day.sleep.stages.remMin)} REM, {measure.text(day.sleep.stages.coreMin)} core, {measure.text(day.sleep.stages.awakeMin)} awake{:else}No stages: the device doesn't tell them apart.{/if}{#if day.sleep.napMin}. Naps: {measure.text(day.sleep.napMin)}{/if}
							</p>
						{/if}
					{:else}
						<p class="value none">No {soFar === null ? 'data' : 'whole day yet'}</p>
					{/if}
					{#if soFar !== null}<p class="pc-callout">Today so far: <span class="pc-num">{measure.text(soFar)}</span></p>{/if}
					<DayChart days={facts.days} {measure} {usual} />
					<p class="pc-section-note">{start ? `Starts ${fullDate(start)}. ` : ''}{gapWords(missing, measure.kind)}{by ? ` From ${by}.` : ''}</p>
				</section>
			{/each}
		</div>
	{:else}
		<div class="pc-empty">
			<span class="pc-empty__icon"><HeartPulse size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">No health data yet</p>
			<p class="pc-empty__body">A free app on your iPhone can send your sleep, heart rate, steps and more from Apple Health.</p>
			<div class="pc-actions"><a class="pc-btn pc-btn--primary" href="/more/health">Set it up</a></div>
		</div>
	{/if}

	<nav class="pc-card is-flush more" aria-label="More health data">
		<a class="pc-row" href="/train/health/doctor">
			<span class="pc-row__lead"><Printer size={20} aria-hidden="true" /></span>
			<span class="pc-row__body"><span class="pc-row__title">For a doctor's visit</span><span class="pc-row__sub">A page to print or save as a PDF, with your questions</span></span>
			<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
		</a>
		<a class="pc-row" href="/train/basis">
			<span class="pc-row__lead"><Dumbbell size={20} aria-hidden="true" /></span>
			<span class="pc-row__body"><span class="pc-row__title">What it changes in your workouts</span><span class="pc-row__sub">And what it doesn't, on purpose</span></span>
			<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
		</a>
		<a class="pc-row" href="/train/body">
			<span class="pc-row__lead"><Scale size={20} aria-hidden="true" /></span>
			<span class="pc-row__body"><span class="pc-row__title">Weight</span><span class="pc-row__sub">{at('weight')?.newestAt ? `Newest from Apple Health: ${dayTime(at('weight')!.newestAt!)}` : 'Nothing from Apple Health yet'}</span></span>
			<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
		</a>
		<a class="pc-row" href="/train/history">
			<span class="pc-row__lead"><Timer size={20} aria-hidden="true" /></span>
			<span class="pc-row__body"><span class="pc-row__title">Workouts</span><span class="pc-row__sub">{at('workout')?.newestAt ? `Newest from Apple Health: ${dayTime(at('workout')!.newestAt!)}` : 'Nothing from Apple Health yet'}</span></span>
			<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
		</a>
		<a class="pc-row" href="/more/health">
			<span class="pc-row__lead"><Smartphone size={20} aria-hidden="true" /></span>
			<span class="pc-row__body"><span class="pc-row__title">What arrived, and setup</span><span class="pc-row__sub">{data.mail ? (lastAt ? `Last received ${ago(lastAt, data.now)}` : 'Nothing received yet') : "What arrived last didn't load"}</span></span>
			<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
		</a>
	</nav>

	{#if shown.length}
		<div class="pc-card folds">
			<details>
				<summary class="pc-headline">Every day in numbers</summary>
				<DaysTable days={facts.days} today={data.today} label="Every day in numbers" />
			</details>
			<details>
				<summary class="pc-headline">How this is worked out</summary>
				<ul class="how">
					<li>Your usual range is the middle half of your own whole days in the last four weeks. It isn't a target, a score or a diagnosis.</li>
					<li>An iPhone and a Watch count the same steps, so only one of them counts at any moment: the one you wore. The other fills the time in between.</li>
					<li>Sleep belongs to the morning it ends on, and naps are apart. Time in bed isn't counted as sleep.</li>
					<li>Heart rate variability is the average of the day (SDNN). The average heart rate is over the day, so a workout doesn't outweigh the rest.</li>
					<li>Days go from midnight to midnight where you are, so a day with a flight is longer or shorter.</li>
					<li>A gap means nothing was recorded. It never means zero.</li>
				</ul>
			</details>
		</div>
	{/if}
</div>

<style>
	.cards {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 20rem), 1fr));
		gap: var(--space-3);
		margin-top: var(--space-4);
	}
	.cards > .pc-card {
		display: flex;
		flex-direction: column;
		margin: 0;
	}
	/* The charts of a row line up, however many lines the words above them take. */
	.cards > .pc-card > :global(.chart) {
		margin-top: auto;
		padding-top: var(--space-3);
	}
	.when {
		margin-top: var(--space-1);
	}
	.value {
		font-size: 28px;
		line-height: 34px;
		font-weight: 700;
		letter-spacing: -0.02em;
	}
	.value.none {
		margin-top: var(--space-2);
		color: var(--ink-2);
		font-size: 20px;
	}
	.again {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-4);
		font-size: 14px;
		line-height: 20px;
		text-decoration: none;
	}
	.more,
	.folds {
		margin-top: var(--space-6);
	}
	.pc-seg {
		max-width: 26rem;
	}
	summary {
		min-height: var(--tap);
		align-content: center;
	}
	details + details {
		border-top: 1px solid var(--hairline);
	}
	.how {
		display: grid;
		gap: var(--space-2);
		max-width: 42rem;
		padding: 0 0 var(--space-2) var(--space-5);
		list-style: disc;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
</style>
