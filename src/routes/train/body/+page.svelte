<script lang="ts">
	import { enhance, type SubmitFunction } from '$app/forms';
	import { ChevronRight, FileHeart, Heart, Plus, Scale, X } from '@lucide/svelte';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import { clockTime, dayTime, monthDay, shortDay as day } from '#lib/dates.js';
	import { waterText } from '#lib/supplements/known.js';
	import { once, postAction } from '#lib/ui/action.js';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { closeSheet, isOpen } from '#lib/ui/sheet.svelte.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * Train · Body (StBody / StBodyLinked): the weight trend and readings from `/v1/body/weight`,
	 * Log weight (StWeigh), and what Apple Health may share (StHealthSheet, `/v1/health/status`).
	 * Weight can arrive from Apple Health on an iPhone (Settings > Apple Health). Linking happens
	 * in the iPhone app; the web saves the choices for it.
	 */
	let { data, form }: PageProps = $props();
	const trend = $derived(data.weights?.trend ?? null);
	const entries = $derived((data.weights?.entries ?? []).filter((e) => !e.deletedAt));
	const health = $derived(data.health);

	const lb = (n: number) => n.toLocaleString('en-US', { minimumFractionDigits: 1, maximumFractionDigits: 1 });
	const signed = (n: number) => `${n > 0 ? '+' : n < 0 ? '−' : '±'}${lb(Math.abs(n))}`;
	const recent = $derived(entries.filter((e) => Date.now() - Date.parse(e.measuredAt) <= 14 * 86_400_000).length);

	// The trend chart: dots for readings, a line for the rolling 7-day average, each at its own
	// time, so a gap between readings shows as a gap.
	const chart = $derived.by(() => {
		const points = trend?.points ?? [];
		if (points.length < 2) return null;
		const values = points.flatMap((p) => [p.weightLb, p.rolling7dLb ?? p.weightLb]);
		const min = Math.min(...values);
		const max = Math.max(...values);
		const span = Math.max(max - min, 1);
		const from = Date.parse(points[0].measuredAt);
		const time = Math.max(Date.parse(points[points.length - 1].measuredAt) - from, 1);
		const x = (i: number) => ((Date.parse(points[i].measuredAt) - from) / time) * 300;
		const y = (v: number) => 100 - ((v - min) / span) * 80;
		const line = points
			.map((p, i) => (p.rolling7dLb === null ? null : `${x(i).toFixed(1)},${y(p.rolling7dLb).toFixed(1)}`))
			.filter(Boolean)
			.join(' ');
		return { dots: points.map((p, i) => ({ id: p.id, cx: x(i), cy: y(p.weightLb) })), line, min, max, first: points[0].measuredAt, last: points.at(-1)!.measuredAt };
	});

	const readRows = [
		{ key: 'weight', name: 'Weight', note: 'From a smart scale or other apps' },
		{ key: 'workouts', name: 'Workouts', note: 'Includes Apple Watch sessions' },
		{ key: 'heartRate', name: 'Heart rate', note: 'Live during workouts, resting daily' },
		{ key: 'activeEnergy', name: 'Active energy', note: 'Move and exercise calories' }
	] as const;
	const writeRows = [
		{ key: 'weight', name: 'Weight', note: 'Readings you log here' },
		{ key: 'workouts', name: 'Workouts', note: 'Sets, time and gear' },
		{ key: 'food', name: 'Food', note: 'Only nutrients with known values' }
	] as const;
	const recordRows = [
		{ key: 'allergies', name: 'Allergies' },
		{ key: 'medications', name: 'Medications' },
		{ key: 'labResults', name: 'Lab results' },
		{ key: 'conditions', name: 'Conditions' }
	] as const;
	const sharing = $derived(
		health
			? [...Object.values(health.readPrefs), ...Object.values(health.writePrefs), ...Object.values(health.recordsPrefs)].filter(Boolean).length
			: 0
	);

	// ---- Log weight ----
	let saving = $state(false);
	const weigh: SubmitFunction = () => {
		saving = true;
		return async ({ result, update }) => {
			try {
				if (result.type === 'success') await closeSheet();
				await update();
				if (result.type === 'success') {
					const logged = result.data?.logged as { weightLb?: number } | undefined;
					showToast(logged?.weightLb ? `Logged ${lb(logged.weightLb)} lb.` : 'Weight logged.');
				}
			} finally {
				saving = false;
			}
		};
	};
	const remove =
		(id: string, weight: number): SubmitFunction =>
		() =>
			async ({ result }) => {
				await refreshQuietly('coach:body');
				// Without an answer it may be gone all the same: the list shows it.
				if (result.type !== 'success' && entries.some((e) => e.id === id)) return showToast("Couldn't remove the reading. Try again.");
				showToast(`Removed ${lb(weight)} lb.`, {
					label: 'Undo',
					run: async () => {
						await postAction('?/restoreWeight', { id });
						await refreshQuietly('coach:body');
						if (!entries.some((e) => e.id === id)) showToast("Couldn't bring the reading back. Try again.");
					}
				});
			};
	// The time as the sheet opens; the reading itself gets the time it is saved.
	const now = $derived.by(() => {
		void isOpen('weigh');
		return clockTime(Date.now());
	});
</script>

<svelte:head><title>Body · Train</title></svelte:head>

{#snippet toggles(title: string, group: 'read' | 'write' | 'records', rows: readonly { key: string; name: string; note?: string }[], prefs: Record<string, boolean>)}
	<h3 class="pc-caption group">{title}</h3>
	<div class="pc-card is-flush">
		{#each rows as row (row.key)}
			<label class="pc-row">
				<span class="pc-row__body">
					<span class="pc-row__title">{row.name}</span>
					<span class="pc-row__meta">{row.note ?? 'From your providers'}</span>
				</span>
				<input class="pc-switch" type="checkbox" role="switch" name={group} value={row.key} defaultChecked={prefs[row.key]} />
			</label>
		{/each}
	</div>
{/snippet}

<div class="page body">
<div class="pc-cols"><div>
	<section class="pc-card" aria-labelledby="trend-h">
		<div class="pc-card__head">
			<div>
				<h2 class="pc-stat__label" id="trend-h">{trend?.avg7dLb != null ? '7-day average' : trend?.latest ? 'Latest' : '7-day average'}</h2>
				{#if trend?.avg7dLb != null}
					<p class="pc-stat-xl">{lb(trend.avg7dLb)}<small class="unit">lb</small></p>
				{:else if trend?.latest}
					<p class="pc-stat-xl">{lb(trend.latest.weightLb)}<small class="unit">lb</small></p>
				{:else}
					<p class="pc-stat-xl is-word">{data.weights ? 'No readings' : 'Unavailable'}</p>
				{/if}
			</div>
			<div class="vs">
				{#if trend?.delta7dLb != null}
					<p class="pc-stat__label">vs previous 7 days</p>
					<p class="pc-title pc-num">{signed(trend.delta7dLb)} lb</p>
				{:else}
					<p class="pc-stat__label">Goal</p>
					{#if data.goalWeight !== null}
						<p class="pc-headline pc-num">{data.goalWeight} lb</p>
					{:else}
						<a class="pc-headline goal" href="/train/setup/goal?from=goals">{data.goalKnown ? 'Not set' : 'Unknown'}</a>
					{/if}
				{/if}
			</div>
		</div>
		{#if chart}
			<svg class="pc-chart" viewBox="-6 0 312 110" preserveAspectRatio="none" role="img" aria-label="Weight trend, {lb(chart.min)} to {lb(chart.max)} lb">
				<line class="pc-chart__grid" x1="0" x2="300" y1="20" y2="20" />
				<line class="pc-chart__grid" x1="0" x2="300" y1="100" y2="100" />
				{#if chart.line}<polyline class="pc-chart__trend" points={chart.line} />{/if}
				<!-- Zero-length round strokes: the chart stretches with its card, the dots stay round. -->
				{#each chart.dots as d (d.id)}{@const at = `M${d.cx.toFixed(1)} ${d.cy.toFixed(1)}h0`}<path class="pc-chart__dot" d={at} /><path class="pc-chart__dot is-fill" d={at} />{/each}
			</svg>
			<p class="axis pc-footnote"><span>{day(chart.first)}</span><span class="pc-num">{lb(chart.max)} / {lb(chart.min)} lb</span><span>{day(chart.last)}</span></p>
		{:else}
			<svg class="pc-chart" viewBox="0 0 300 110" preserveAspectRatio="none" aria-hidden="true">
				<line class="pc-chart__grid" x1="0" x2="300" y1="20" y2="20" />
				<line class="pc-chart__grid" x1="0" x2="300" y1="100" y2="100" />
			</svg>
			<p class="pc-footnote empty-note">{entries.length === 1 ? 'One more reading and the trend starts.' : 'Log a weight and the trend starts here.'}</p>
		{/if}
		<!-- In creatine's first weeks the note under it says why there is no pace yet. -->
		{#if data.toGoal && entries.length}
			<p class="pc-callout to-goal"><b>{data.toGoal.goalLb} lb{data.toGoal.by ? ` by ${monthDay(`${data.toGoal.by}T12:00`)}` : ''}</b>{#if !data.weights?.water || data.toGoal.outlook !== 'tooEarly'}{data.toGoal.text}{/if}</p>
		{/if}
		{#if data.weights?.water}<p class="pc-callout water" role="note">{waterText(data.weights.water)}</p>{/if}
		<a class="pc-btn pc-btn--lg pc-btn--primary" href="#weigh"><Plus size={18} aria-hidden="true" />Log weight</a>
	</section>

	<section aria-labelledby="readings-h">
		<div class="pc-sh">
			<h2 class="pc-sh__title" id="readings-h">Readings</h2>
			<span class="pc-sh__meta">{entries.length ? `${recent} in 14 days` : 'none yet'}</span>
		</div>
		{#if form?.reading}<p class="pc-error reading" role="alert">{form.reading}</p>{/if}
		{#if entries.length}
			<ul class="pc-card is-flush pc-list">
				{#each entries.slice(0, 14) as e (e.id)}
					<li class="pc-row">
						<span class="pc-row__body">
							<span class="pc-row__title pc-num">{lb(e.weightLb)} lb</span>
							<span class="pc-row__meta">{day(e.measuredAt)} · {e.source === 'appleHealth' ? `${e.deviceName ? `${e.deviceName} · ` : ''}Apple Health` : 'Manual'}</span>
						</span>
						{#if e.deltaLb !== null}<span class="pc-row__trail">{signed(e.deltaLb)}</span>{/if}
						<form method="POST" action="?/removeWeight" use:enhance={once(remove(e.id, e.weightLb))}>
							<input type="hidden" name="id" value={e.id} />
							<button class="pc-iconbtn remove" aria-label="Remove {lb(e.weightLb)} lb from {day(e.measuredAt)}"><X size={16} aria-hidden="true" /></button>
						</form>
					</li>
				{/each}
			</ul>
		{:else}
			<div class="pc-empty">
				<span class="pc-empty__icon"><Scale size={24} aria-hidden="true" /></span>
				<p class="pc-empty__title">No readings yet</p>
				<p class="pc-empty__body">Weights you log, or that Apple Health sends from a scale, are listed here.</p>
			</div>
		{/if}
	</section>

	</div><div>
	<section aria-labelledby="health-h">
		<div class="pc-sh">
			<h2 class="pc-sh__title" id="health-h">Apple Health</h2>
			{#if health?.linked}<span class="pc-pill pc-pill--good">Connected</span>{:else if data.weightReceivedAt}<span class="pc-pill pc-pill--good">Receiving</span>{:else}<span class="pc-pill">Not linked</span>{/if}
		</div>
		<div class="pc-card">
			<div class="intro">
				<span class="pc-empty__icon icon" style:background="var(--protein-tint)" style:color="var(--protein)"><Heart size={22} aria-hidden="true" /></span>
				<div>
					{#if health?.linked}
						<p class="pc-headline">{health.deviceName ?? 'Apple Health'}</p>
						<p class="pc-callout">
							Sharing {sharing} {sharing === 1 ? 'type' : 'types'}.{health.lastSyncedAt
								? ` Last synced ${dayTime(health.lastSyncedAt)}.`
								: ' Not synced yet.'}
						</p>
					{:else if data.weightReceivedAt}
						<p class="pc-headline">Weight from your iPhone</p>
						<p class="pc-callout">
							Last received {dayTime(data.weightReceivedAt)}.
						</p>
					{:else}
						<p class="pc-headline">Bring in Apple Health</p>
						<p class="pc-callout">
							A free app on your iPhone can send your weight, workouts, sleep, heart rate and activity here.
						</p>
					{/if}
				</div>
			</div>
			{#if !health?.linked}
				<a class="pc-btn pc-btn--lg" href="/more/health">{data.weightReceivedAt ? 'Apple Health settings' : 'Set it up'}</a>
			{/if}
			{#if health}
				<a class={['pc-btn pc-btn--lg', health.linked ? 'pc-btn--primary' : 'later']} href="#health">
					{health.linked ? 'Choose what to share' : 'Choices for the iPhone app'}
				</a>
			{:else}
				<p class="pc-section-note">Apple Health settings didn't load. Reload to try again.</p>
			{/if}
		</div>
	</section>

	<section aria-labelledby="records-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="records-h">Health records</h2></div>
		<div class="pc-card">
			<div class="intro">
				<span class="pc-empty__icon icon" style:background="var(--energy-tint)" style:color="var(--energy)"><FileHeart size={22} aria-hidden="true" /></span>
				<div>
					<p class="pc-headline">Records from your providers</p>
					<p class="pc-callout">Allergies, medications, lab results and conditions through Apple Health Records. Read-only, and you pick each type.</p>
				</div>
			</div>
			{#if health}<a class="pc-btn pc-btn--lg" href="#health">Choose records</a>{/if}
		</div>
	</section>

	<section aria-labelledby="progress-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="progress-h">Progress</h2></div>
		<div class="pc-card is-flush">
			<a class="pc-row" href="/train/progress">
				<span class="pc-row__body"><span class="pc-row__title">Clips and photos</span><span class="pc-row__sub">Before and after, kept on this device</span></span>
				<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
			</a>
		</div>
	</section>
	</div></div>
</div>

<!-- StWeigh -->
<Sheet id="weigh" title="Log weight" initiallyOpen={!!form?.weigh}>
	<form class="weigh" method="POST" action="?/weigh" use:enhance={weigh}>
		<input type="hidden" name="requestId" value={data.requestId} />
		<label class="pc-field big">
			<span class="pc-sr">Weight in pounds</span>
			<!-- svelte-ignore a11y_autofocus (the sheet's only field, focused when the sheet opens) -->
			<input
				name="weightLb"
				inputmode="decimal"
				placeholder={trend?.latest ? lb(trend.latest.weightLb) : '0.0'}
				autocomplete="off"
				required
				autofocus
				defaultValue={form?.weigh?.value ?? ''}
			/>
			<span class="pc-field__affix">lb</span>
		</label>
		<dl class="pc-card is-flush">
			<div class="pc-row is-fact"><dt class="pc-row__meta">When</dt><dd>Today · <span class="pc-num">{now}</span></dd></div>
			<div class="pc-row is-fact">
				<dt class="pc-row__meta">Saved to</dt>
				<dd>Personal Coach{health?.linked && health.writePrefs.weight ? ', then Apple Health' : ''}</dd>
			</div>
		</dl>
		{#if form?.weigh?.message}<p class="pc-error" role="alert">{form.weigh.message}</p>{/if}
		<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>{saving ? 'Saving…' : 'Save'}</button>
	</form>
</Sheet>

<!-- StHealthSheet -->
{#if health}
	<Sheet id="health" title="Apple Health" closeLabel="Done">
		<p class="pc-callout lead">
			{health.linked
				? 'Pick what Personal Coach may read and write. iPhone asks once more for each type.'
				: 'Not linked yet: link Apple Health in the iPhone app. What you pick here is saved and used once it is linked. Data stays on your devices.'}
		</p>
		<SettingsForm version={health.version} action="?/health" message={form && 'message' in form ? String(form.message) : undefined}>
			<div>{@render toggles('Read from Apple Health', 'read', readRows, health.readPrefs)}</div>
			<div>{@render toggles('Write to Apple Health', 'write', writeRows, health.writePrefs)}</div>
			<div>{@render toggles('Health records · read-only', 'records', recordRows, health.recordsPrefs)}</div>
		</SettingsForm>
		<p class="pc-section-note">Records come from providers you connect in the Health app. Personal Coach only reads them.</p>
	</Sheet>
{/if}

<style>
	.to-goal {
		margin-block: var(--space-3) var(--space-4);
		color: var(--ink-2);
	}
	.to-goal b {
		display: block;
		color: var(--ink);
		font-weight: 600;
	}
	.water {
		margin-bottom: var(--space-3);
	}
	.unit {
		margin-left: 4px;
		color: var(--ink-3);
		font-size: 16px;
		font-weight: 600;
		letter-spacing: 0;
	}
	.is-word {
		margin-top: 2px;
		color: var(--ink-2);
		font-size: 28px;
		line-height: 40px;
	}
	.vs {
		text-align: right;
	}
	.vs p,
	.goal {
		margin-top: 2px;
	}
	.goal {
		color: var(--done);
		text-decoration: none;
	}
	.axis {
		display: flex;
		justify-content: space-between;
		margin: 0 0 var(--space-4);
	}
	.empty-note {
		margin: -64px 0 52px;
		text-align: center;
	}
	.reading {
		padding: 0 var(--space-1) var(--space-2);
	}
	.remove {
		width: 36px;
		height: 36px;
		color: var(--ink-3);
	}
	.intro {
		display: flex;
		gap: var(--space-3);
		margin-bottom: var(--space-4);
	}
	.icon {
		flex: none;
		margin: 0;
	}
	.later {
		margin-top: var(--space-2);
	}
	.intro .pc-callout {
		margin-top: 4px;
		font-weight: 400;
	}
	.weigh {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.big {
		min-height: 64px;
	}
	/* The last weight, as a hint: it must not pass for a typed one. */
	.big input::placeholder {
		font-weight: 400;
	}
	.big input {
		font-size: 28px;
		font-weight: 700;
		text-align: start;
	}
	.lead {
		font-weight: 400;
	}
	.group {
		margin: 0 var(--space-1) var(--space-2);
	}
	dd {
		margin: 0;
		font-weight: 600;
	}
</style>
