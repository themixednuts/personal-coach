<script lang="ts">
	/**
	 * Money › Bills: what's due (on or before today) and what's coming in the next five weeks,
	 * from the budget's scheduled transactions. Entering one makes it a real transaction; skipping
	 * moves to the next occurrence.
	 */
	import { enhance, type SubmitFunction } from '$app/forms';
	import { invalidateAll } from '$app/navigation';
	import { Plus, Repeat } from '@lucide/svelte';
	import MoneyGate from '#lib/money/MoneyGate.svelte';
	import SyncStrip from '#lib/money/SyncStrip.svelte';
	import { ago, dayLabel, frequencyText } from '#lib/money/labels.js';
	import { money as format } from '#lib/money.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const view = $derived(data.view);
	const currency = $derived(view.summary.currency);
	const money = (value: number) => format(value, { currency, signed: value > 0 });
	const canWrite = $derived(view.summary.canWrite);
	const bills = $derived((view.data?.bills.scheduledTransactions ?? []).filter((b) => b.status === 'active'));
	const today = $derived(view.data?.bills.today ?? data.today);
	const due = $derived(bills.filter((b) => b.dueOccurrenceDates.some((d) => d <= today)));
	const upcoming = $derived(bills.filter((b) => !b.dueOccurrenceDates.some((d) => d <= today)));
	const accounts = $derived((view.data?.accounts.accounts ?? []).filter((a) => a.status !== 'closed'));
	const accountName = (id: string) => accounts.find((a) => a.id === id)?.name ?? 'an account';
	const groups = $derived((view.data?.plan.groups ?? []).filter((g) => !g.hidden));
	const failedForm = $derived(form && 'form' in form && 'message' in form ? String(form.form) : null);
	const failure = $derived(form && 'message' in form ? String(form.message) : null);
	const dueTotal = $derived(due.reduce((sum, b) => sum + b.amountMilliunits * b.dueOccurrenceDates.filter((d) => d <= today).length, 0));

	let sheet = $state(false);
	let saving = $state(false);
	const write =
		(close = true): SubmitFunction =>
		() => {
			saving = true;
			return async ({ result, update }) => {
				try {
					if (result.type === 'success' && result.data && 'ok' in result.data) {
						if (close) sheet = false;
						await invalidateAll();
						showToast(String(result.data.message));
					} else await update({ reset: false });
				} finally {
					saving = false;
				}
			};
		};
	const units: Record<string, string> = { daily: 'days', weekly: 'weeks', monthly: 'months', yearly: 'years' };
	const every = (b: (typeof bills)[number]) =>
		b.interval && b.interval > 1 && units[b.frequency] ? `Every ${b.interval} ${units[b.frequency]}` : (frequencyText[b.frequency] ?? b.frequency);
	const next = (b: (typeof bills)[number]) => b.dueOccurrenceDates[0] ?? b.nextOccurrenceDate;
</script>

<svelte:head><title>Bills · Money</title></svelte:head>

{#snippet billRow(bill: (typeof bills)[number], isDue: boolean)}
	{@const day = next(bill)}
	<li class="pc-row bill">
		<span class="pc-thumb is-sm"><Repeat size={18} aria-hidden="true" /></span>
		<span class="pc-row__body">
			<span class="pc-row__title">{bill.payee}</span>
			<span class="pc-row__meta"
				>{day ? `${isDue ? 'Due' : 'Next'} ${dayLabel(day)}` : 'No next date'}{bill.dueOccurrenceDates.length > 1 ? ` · ${bill.dueOccurrenceDates.length} occurrences` : ''} · {every(bill)} · {bill.transferAccountName ? `to ${bill.transferAccountName}` : (bill.categoryName ?? (bill.categoryKind === 'ready-to-assign' ? 'Ready to assign' : 'Split'))} · {accountName(bill.accountId)}</span
			>
		</span>
		<span class="pc-row__trail pc-num amt">{money(bill.amountMilliunits)}</span>
		{#if canWrite && day}
			<div class="pc-actions acts">
				<form method="POST" action="?/enter" use:enhance={write(false)}>
					<input type="hidden" name="requestId" value={data.requestIds.enter} />
					<input type="hidden" name="id" value={bill.id} />
					<input type="hidden" name="revision" value={bill.revision} />
					<input type="hidden" name="occurrenceDate" value={day} />
					<button class="pc-btn pc-btn--sm" disabled={saving}>Enter now</button>
				</form>
				<form method="POST" action="?/skip" use:enhance={write(false)}>
					<input type="hidden" name="requestId" value={data.requestIds.skip} />
					<input type="hidden" name="id" value={bill.id} />
					<input type="hidden" name="revision" value={bill.revision} />
					<input type="hidden" name="occurrenceDate" value={day} />
					<button class="pc-btn pc-btn--sm" disabled={saving}>Skip</button>
				</form>
				<details>
					<summary class="pc-btn pc-btn--sm pc-btn--plain">End…</summary>
					<form method="POST" action="?/end" use:enhance={write(false)}>
						<input type="hidden" name="requestId" value={data.requestIds.end} />
						<input type="hidden" name="id" value={bill.id} />
						<input type="hidden" name="revision" value={bill.revision} />
						<button class="pc-btn pc-btn--sm pc-btn--accent" disabled={saving}>End this bill</button>
					</form>
				</details>
			</div>
		{/if}
		{#if failedForm === `bill:${bill.id}`}<p class="error acts" role="alert">{failure}</p>{/if}
	</li>
{/snippet}

<div class="page bills">
	{#if view.gate}
		<MoneyGate gate={view.gate} glance={false} />
	{:else if view.refused}
		<p class="pc-callout" role="alert">{view.refused.message}</p>
	{:else if view.data}
		<section class="pc-card hero" aria-labelledby="due-h">
			<h2 class="pc-stat__label" id="due-h">Due now</h2>
			<p class="pc-stat-xl pc-num">{due.length ? format(-dueTotal, { currency }) : 'Nothing due'}</p>
			<p class="pc-row__meta">{due.length} {due.length === 1 ? 'bill' : 'bills'} on or before {dayLabel(today)}{view.fetchedAt ? ` · as of ${ago(view.fetchedAt)}` : ''}</p>
		</section>
		<SyncStrip counts={view.summary.outbox} />

		{#if due.length}
			<section aria-labelledby="due-list-h">
				<div class="pc-sh"><h2 class="pc-sh__title" id="due-list-h">Due</h2></div>
				<ul class="pc-card is-flush pc-list">{#each due as bill (bill.id)}{@render billRow(bill, true)}{/each}</ul>
			</section>
		{/if}
		<section aria-labelledby="next-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="next-h">Next five weeks</h2><span class="pc-sh__meta">{upcoming.length}</span></div>
			<ul class="pc-card is-flush pc-list">
				{#each upcoming as bill (bill.id)}{@render billRow(bill, false)}{:else}<li class="pc-row"><span class="pc-row__meta">No bills scheduled in the next five weeks.</span></li>{/each}
			</ul>
		</section>
		{#if canWrite}
			<div class="pc-actions add"><a class="pc-btn" href="#add-bill" onclick={(e) => { e.preventDefault(); sheet = true; }}><Plus size={16} aria-hidden="true" />Add bill</a></div>
		{/if}
	{/if}
</div>

{#if view.data && canWrite}
	<Sheet id="add-bill" title="Add bill" bind:open={sheet} initiallyOpen={failedForm === 'add'}>
		<form class="sheet-form" method="POST" action="?/add" use:enhance={write()}>
			<input type="hidden" name="requestId" value={data.requestIds.add} />
			{#if view.revision !== null}<input type="hidden" name="revision" value={view.revision} />{/if}
			<label class="pc-field"><span>Payee</span><input name="payee" required maxlength="100" placeholder="Landlord" autocomplete="off" /></label>
			<div class="pc-seg wide" role="radiogroup" aria-label="Direction">
				<label><input type="radio" name="direction" value="outflow" checked /> Outflow</label>
				<label><input type="radio" name="direction" value="inflow" /> Inflow</label>
			</div>
			<label class="pc-field">
				<span>Amount</span>
				<span class="pc-field__affix" aria-hidden="true">$</span>
				<input class="pc-num" name="amount" inputmode="decimal" required placeholder="0.00" autocomplete="off" />
			</label>
			<label class="pc-field">
				<span>Account</span>
				<select name="accountId" required>{#each accounts as a (a.id)}<option value={a.id}>{a.name}</option>{/each}</select>
			</label>
			<label class="pc-field">
				<span>Category</span>
				<select name="category" required>
					<option value="" disabled selected>Choose…</option>
					<option value="rta">Ready to assign (income)</option>
					{#each groups as g (g.id)}<optgroup label={g.name}>{#each g.categories.filter((c) => !c.hidden) as c (c.id)}<option value={`category:${c.id}`}>{c.name}</option>{/each}</optgroup>{/each}
				</select>
			</label>
			<label class="pc-field">
				<span>How often</span>
				<select name="frequency">{#each Object.entries(frequencyText) as [value, label] (value)}<option {value} selected={value === 'monthly'}>{label}</option>{/each}</select>
			</label>
			<label class="pc-field"><span>Every (1 = each time)</span><input name="interval" type="number" min="1" max="99" value="1" /></label>
			<label class="pc-field"><span>Next date</span><input name="nextOccurrenceDate" type="date" required value={data.today} /></label>
			{#if failedForm === 'add'}<p class="error" role="alert">{failure}</p>{/if}
			<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>Add bill</button>
		</form>
	</Sheet>
{/if}

<style>
	.bills > section {
		margin-top: var(--space-4);
	}
	.bills > section:first-child {
		margin-top: 0;
	}
	.bill {
		flex-wrap: wrap;
	}
	.amt {
		font-weight: 700;
		color: var(--ink);
	}
	.acts {
		flex-basis: 100%;
		margin-top: var(--space-1);
		padding-inline-start: 52px;
	}
	.acts details[open] > summary {
		display: none;
	}
	.add {
		margin-top: var(--space-3);
	}
	.sheet-form {
		display: grid;
		gap: var(--space-3);
	}
	.pc-seg.wide {
		display: flex;
	}
	.pc-seg.wide > label {
		flex: 1;
	}
	.error {
		color: var(--danger);
		font-size: 13px;
		font-weight: 600;
	}
</style>
