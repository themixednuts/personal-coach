<script lang="ts">
	/**
	 * Money › Reports, as the budget computes them: spending by category for a month with its
	 * trend, income against spending, net worth, and age of money (unknown until there is enough
	 * history; never shown as 0).
	 */
	import { ChevronLeft, ChevronRight } from '@lucide/svelte';
	import MoneyGate from '#lib/money/MoneyGate.svelte';
	import { ago, shiftMonth } from '#lib/money/labels.js';
	import { money as format } from '#lib/money.js';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	const view = $derived(data.view);
	const currency = $derived(view.summary.currency);
	const money = (value: number, signed = false) => format(value, { currency, signed });
	const spending = $derived(view.data?.spending ?? null);
	const months = $derived(view.data?.incomeExpense.months ?? []);
	const points = $derived(view.data?.netWorth.points ?? []);
	const age = $derived(view.data?.age ?? null);
	const maxFlow = $derived(Math.max(1, ...months.flatMap((m) => [m.incomeMilliunits, m.spendingMilliunits])));
	const worthRange = $derived.by(() => {
		const values = points.map((p) => p.netWorthMilliunits);
		const low = Math.min(0, ...values);
		const high = Math.max(1, ...values);
		return { low, span: high - low || 1 };
	});
	const short = (label: string) => label.split(' ')[0].slice(0, 3);
</script>

<svelte:head><title>Reports · Money</title></svelte:head>

<div class="page reports">
	{#if view.gate}
		<MoneyGate gate={view.gate} glance={false} />
	{:else if view.refused}
		<section class="pc-empty" aria-labelledby="refused-h">
			<h2 class="pc-empty__title" id="refused-h">Your budget refused this</h2>
			<p class="pc-empty__body">{view.refused.message}</p>
			<div class="pc-actions"><a class="pc-btn" href="/money/reports">This month</a></div>
		</section>
	{:else if spending}
		<section class="pc-card" aria-labelledby="spend-h">
			<div class="pc-card__head">
				<h2 class="pc-stat__label" id="spend-h">Spending</h2>
				<nav class="month" aria-label="Report month">
					<a class="pc-iconbtn" href={`?month=${shiftMonth(spending.month, -1)}`} data-sveltekit-noscroll aria-label="Previous month"><ChevronLeft size={18} aria-hidden="true" /></a>
					<span class="pc-footnote">{spending.monthLabel}</span>
					<a class="pc-iconbtn" href={`?month=${shiftMonth(spending.month, 1)}`} data-sveltekit-noscroll aria-label="Next month"><ChevronRight size={18} aria-hidden="true" /></a>
				</nav>
			</div>
			<p class="pc-stat-xl pc-num">{money(spending.totalSpendingMilliunits)}</p>
			{#if spending.categories.length}
				<ul class="shares" aria-label="Spending by category">
					{#each spending.categories as c, i (i)}
						<li>
							<span class="row"><span>{c.name}{c.groupName ? ` · ${c.groupName}` : ''}</span><span class="pc-num">{money(c.amountMilliunits)} · {(c.shareBasisPoints / 100).toFixed(1)}%</span></span>
							<span class="pc-bar" aria-hidden="true"><i style:width="{c.shareBasisPoints / 100}%"></i></span>
						</li>
					{/each}
				</ul>
			{:else}
				<p class="pc-row__meta">No spending in {spending.monthLabel}.</p>
			{/if}
			{#if view.fetchedAt}<p class="pc-row__meta">As of {ago(view.fetchedAt)}</p>{/if}
		</section>

		<section aria-labelledby="flow-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="flow-h">Income and spending</h2></div>
			<div class="pc-card">
				<table class="flow">
					<thead><tr><th scope="col">Month</th><th scope="col">Income</th><th scope="col">Spending</th><th scope="col">Net</th></tr></thead>
					<tbody>
						{#each months as m, i (i)}
							<tr>
								<th scope="row">{short(m.monthLabel)}</th>
								<td class="pc-num"><span class="bar in" style:width="{(m.incomeMilliunits / maxFlow) * 100}%"></span>{money(m.incomeMilliunits)}</td>
								<td class="pc-num"><span class="bar out" style:width="{(m.spendingMilliunits / maxFlow) * 100}%"></span>{money(m.spendingMilliunits)}</td>
								<td class="pc-num" class:negative={m.netMilliunits < 0}>{money(m.netMilliunits, true)}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		</section>

		<section aria-labelledby="worth-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="worth-h">Net worth</h2>{#if points.length}<span class="pc-sh__meta pc-num">{money(points[points.length - 1].netWorthMilliunits)}</span>{/if}</div>
			<div class="pc-card">
				{#if points.length}
					<ol class="worth" aria-label="Net worth by month">
						{#each points as p, i (i)}
							<li title={`${p.monthLabel}: ${money(p.netWorthMilliunits)}`}>
								<span class="col" class:negative={p.netWorthMilliunits < 0} style:height="{Math.max(2, ((p.netWorthMilliunits - worthRange.low) / worthRange.span) * 100)}%"></span>
								<span class="pc-sr">{p.monthLabel}: {money(p.netWorthMilliunits)}</span>
								<span class="lbl" aria-hidden="true">{short(p.monthLabel)}</span>
							</li>
						{/each}
					</ol>
				{:else}
					<p class="pc-row__meta">No months to show yet.</p>
				{/if}
			</div>
		</section>

		<section aria-labelledby="age-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="age-h">Age of money</h2></div>
			<div class="pc-card">
				{#if age?.days !== null && age?.days !== undefined}
					<p class="pc-stat-xl pc-num">{age.days} {age.days === 1 ? 'day' : 'days'}</p>
					<p class="pc-row__meta">Based on the last {age.basedOnCount} outflows.</p>
				{:else}
					<p class="pc-body">Not known yet</p>
					<p class="pc-row__meta">Your budget needs more history to work this out.</p>
				{/if}
			</div>
		</section>
	{/if}
</div>

<style>
	.reports > section + section {
		margin-top: var(--space-4);
	}
	/* Desktop: two up, so a name isn't a page away from its amount. */
	@media (min-width: 70rem) {
		.reports:has(> section + section) {
			display: grid;
			grid-template-columns: repeat(2, minmax(0, 1fr));
			align-items: start;
			gap: var(--space-6);
		}
		.reports > section + section,
		.reports > section > .pc-sh {
			margin-top: 0;
		}
	}
	.pc-card__head {
		align-items: center;
	}
	.month {
		display: flex;
		align-items: center;
		margin: -8px -8px -8px 0;
		color: var(--ink-2);
	}
	.shares {
		display: grid;
		gap: var(--space-3);
		margin: var(--space-3) 0;
		padding: 0;
		list-style: none;
	}
	.shares .row {
		display: flex;
		justify-content: space-between;
		gap: var(--space-3);
		font-size: 14px;
	}
	.shares .row > span:first-child {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.shares .row > span:last-child {
		flex: none;
	}
	.flow {
		width: 100%;
		border-collapse: collapse;
		font-size: 14px;
	}
	.flow th,
	.flow td {
		padding: var(--space-2) var(--space-1);
		text-align: end;
		position: relative;
	}
	.flow th:first-child {
		text-align: start;
	}
	.flow thead th {
		color: var(--ink-3);
		font-size: 12px;
	}
	.bar {
		position: absolute;
		inset-block-end: 2px;
		inset-inline-end: var(--space-1);
		height: 3px;
		border-radius: 2px;
	}
	.bar.in {
		background: var(--done);
	}
	.bar.out {
		background: var(--accent);
	}
	.negative {
		color: var(--danger);
	}
	.worth {
		display: flex;
		align-items: flex-end;
		gap: 4px;
		height: 140px;
		margin: 0;
		padding: 0 0 18px;
		list-style: none;
	}
	.worth li {
		position: relative;
		flex: 1;
		height: 100%;
		display: flex;
		align-items: flex-end;
	}
	.col {
		width: 100%;
		border-radius: 4px 4px 0 0;
		background: var(--done);
	}
	.col.negative {
		background: var(--danger);
	}
	.lbl {
		position: absolute;
		inset-block-end: -18px;
		inset-inline: 0;
		text-align: center;
		font-size: 10px;
		color: var(--ink-3);
	}
</style>
