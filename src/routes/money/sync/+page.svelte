<script lang="ts">
	/**
	 * Waiting to sync: changes kept by your coach server, not (yet) in the budget or any balance.
	 * Cash entries wait for their details; waiting changes send themselves in order once the budget
	 * answers; refused ones stay on the review list with the budget's reason until discarded. One
	 * that was sent without an answer may already be saved: it says so, and can't be discarded
	 * until the budget settles it.
	 */
	import { enhance } from '$app/forms';
	import { RefreshCw } from '@lucide/svelte';
	import { cashText } from '#lib/cash.js';
	import { dayLabel } from '#lib/dates.js';
	import { answeredItem } from '#lib/money/bank.js';
	import { followedText, gateKey, gateTitle, operationLabel, reasonText } from '#lib/money/labels.js';
	import { submitChange } from '#lib/money/submit.js';
	import { money } from '#lib/money.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { keepTyping } from '#lib/ui/typing.js';
	import { unfolded } from '#lib/ui/unfolded.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	type Item = (typeof data.outbox.items)[number];
	const live = $derived(data.outbox.items.filter((i) => !i.discardedAt && !i.appliedAt));
	const details = $derived(live.filter((i) => i.state === 'needsDetails'));
	const waiting = $derived(live.filter((i) => i.state === 'waiting'));
	const review = $derived(live.filter((i) => i.state === 'review'));
	const discarded = $derived(data.outbox.items.filter((i) => i.discardedAt && !i.appliedAt));
	const failedForm = $derived(form && 'form' in form && 'message' in form && !('ok' in form) ? String(form.form) : null);
	const failure = $derived(form && 'message' in form ? String(form.message) : null);
	const unknown = $derived(live.some((i) => i.outcomeUnknown));
	const canSend = $derived(data.summary.connected && data.summary.canWrite && !!data.accounts);

	let saving = $state(false);
	const write = submitChange((sending) => (saving = sending));

	const body = (item: Item) => (item.body && typeof item.body === 'object' ? (item.body as Record<string, unknown>) : {});
	/** What the change is, from its own body: an amount, a payee or memo, a date. */
	function describe(item: Item) {
		const b = body(item);
		if (item.operation === 'addTransaction' && item.state === 'needsDetails' && typeof b.amountMilliunits === 'number')
			return cashText({ amountCents: Math.abs(b.amountMilliunits) / 10, memo: typeof b.memo === 'string' && b.memo ? b.memo : null });
		const parts = [operationLabel(item.operation)];
		const bank = data.bankItems[answeredItem(item.path) ?? ''];
		if (bank) parts.push(bank.description, money(bank.amount, { signed: bank.amount > 0 }));
		if (typeof b.payee === 'string' && b.payee) parts.push(b.payee);
		if (typeof b.amountMilliunits === 'number') parts.push(money(b.amountMilliunits, { signed: b.amountMilliunits > 0 }));
		else if (typeof b.assignedMilliunits === 'number') parts.push(`Assigned ${money(b.assignedMilliunits)}`);
		return parts.join(' · ');
	}
	/** What was entered before, when the budget refused it. */
	function entered(item: Item) {
		const b = body(item);
		const text = (value: unknown) => (typeof value === 'string' ? value : '');
		const category = text(b.categoryId);
		return {
			accountId: text(b.accountId),
			payee: text(b.payee),
			category: b.categoryKind === 'ready-to-assign' ? 'rta' : category ? `category:${category}` : ''
		};
	}
	const day = (item: Item) => {
		const b = body(item);
		return typeof b.date === 'string' ? dayLabel(b.date) : dayLabel(item.createdAt);
	};
	const lastError: Record<string, string> = {
		unreachable: "Your budget couldn't be reached",
		maintenance: "Your budget wasn't taking changes",
		reauthRequired: 'Your budget connection expired; reconnect in Settings › Budget'
	};
	/** Why it hasn't gone, agreeing with the status above: an old "expired" means nothing without an address. */
	const waitingOn = (item: Item) => {
		if (!item.lastError) return '';
		if (data.gate && gateKey(data.gate) === 'notConfigured') return " · Your budget isn't set up";
		return ` · ${lastError[item.lastError] ?? item.lastError}`;
	};
	/** Filed under what is set aside for a card or a loan, which the budget doesn't take. */
	function setAside(item: Item) {
		const b = body(item);
		const lines = Array.isArray(b.splitLines) ? (b.splitLines as Record<string, unknown>[]) : [];
		return [b, ...lines].some((line) => data.setAside.includes(String(line.categoryId)));
	}
	const payCard =
		'Here, paying a card is a transfer: open the account that pays it, then Add, then Transfer. For anything else, choose another category.';
	const problemOf = (item: Item) => {
		const p = item.problem && typeof item.problem === 'object' ? (item.problem as { message?: unknown }) : null;
		return typeof p?.message === 'string' ? p.message : null;
	};
</script>

<svelte:head><title>Waiting to sync · Money</title></svelte:head>

{#snippet discard(item: Item, label = 'Discard')}
	<form method="POST" action="?/discard" data-form={`item:${item.id}`} use:enhance={write}>
		<input type="hidden" name="id" value={item.id} />
		<button class="pc-btn pc-btn--sm" disabled={saving} aria-label={`${label} ${describe(item)}`}>{label}</button>
	</form>
{/snippet}

{#snippet problem(item: Item)}
	{#if failedForm === `item:${item.id}`}<p class="pc-error" role="alert">{failure}</p>{/if}
{/snippet}

<div class="page narrow">
	<PageHeader title="Waiting to sync" back={{ href: '/money', label: 'Money' }} />
	<p class="pc-row__meta intro">
		{#if unknown}Kept on your coach server until your budget confirms it. A change that may already be saved was sent, but no answer came back: don't enter it again.
		{:else}Kept on your coach server. None of this is in your budget or any balance until it syncs.{/if}
	</p>

	{#if data.gate}
		<p class="pc-callout" role="status"><strong>{gateTitle[gateKey(data.gate)]}.</strong> {data.gate.message}</p>
	{/if}

	<section aria-labelledby="details-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="details-h">Cash entries</h2><span class="pc-sh__meta">{details.length}</span></div>
		<ul class="pc-card is-flush pc-list">
			{#each details as item (item.id)}
				{@const before = entered(item)}
				<li class="pc-row entry">
					<span class="pc-row__body">
						<span class="pc-row__title">{describe(item)}</span>
						<span class="pc-row__meta">Spent {day(item)} · needs account, payee and category</span>
						{#if problemOf(item)}
							<span class="reason">Your budget refused it: {problemOf(item)}</span>
							{#if setAside(item)}<span class="reason quiet">{payCard}</span>{/if}
						{/if}
					</span>
					{#if canSend}
						<details class="complete" {...unfolded(failedForm === `item:${item.id}`)}>
							<summary class="pc-btn pc-btn--sm pc-btn--primary">Add details</summary>
							<form class="fields" method="POST" action="?/complete" data-form={`item:${item.id}`} {@attach keepTyping(item.id)} use:enhance={write}>
								<input type="hidden" name="id" value={item.id} />
								<input type="hidden" name="requestId" value={data.requestIds[item.id]} />
								<label class="pc-field">
									<span>Account</span>
									<select name="accountId" required>
										{#each data.accounts ?? [] as a (a.id)}<option value={a.id} selected={a.id === before.accountId}>{a.name}</option>{/each}
									</select>
								</label>
								<label class="pc-field">
									<span>Payee</span>
									<input name="payee" required maxlength="100" autocomplete="off" placeholder="Where it was spent" defaultValue={before.payee} />
								</label>
								<label class="pc-field">
									<span>Category</span>
									<select name="category" required>
										<option value="" disabled selected={!before.category}>Choose…</option>
										<option value="rta" selected={before.category === 'rta'}>Ready to assign</option>
										{#each data.groups ?? [] as g (g.name)}<optgroup label={g.name}>{#each g.categories as c (c.id)}<option value={`category:${c.id}`} selected={before.category === `category:${c.id}`}>{c.name}</option>{/each}</optgroup>{/each}
									</select>
								</label>
								<button class="pc-btn pc-btn--primary" disabled={saving}>Send to budget</button>
							</form>
						</details>
					{:else}
						<span class="pc-row__meta">Connect your budget to send it.</span>
					{/if}
					{@render discard(item)}
					{@render problem(item)}
				</li>
			{:else}
				<li class="pc-row"><span class="pc-row__meta">No cash entries waiting. Add one from Money.</span></li>
			{/each}
		</ul>
	</section>

	<section aria-labelledby="waiting-h">
		<div class="pc-sh">
			<h2 class="pc-sh__title" id="waiting-h">Waiting to sync</h2>
			<span class="pc-sh__meta">{waiting.length}</span>
		</div>
		<ul class="pc-card is-flush pc-list">
			{#each waiting as item (item.id)}
				<li class="pc-row entry">
					<span class="pc-row__body">
						<span class="pc-row__title">{describe(item)}</span>
						<span class="pc-row__meta">{day(item)}{waitingOn(item)}{item.attempts ? ` · tried ${item.attempts}×` : ''}</span>
						{#if item.outcomeUnknown}<span class="reason">It was sent without an answer, so it may already be saved. You can discard it once your budget answers.</span>{/if}
					</span>
					{#if !item.outcomeUnknown}{@render discard(item)}{/if}
					{@render problem(item)}
				</li>
			{:else}
				<li class="pc-row"><span class="pc-row__meta">Nothing waiting.</span></li>
			{/each}
		</ul>
		{#if waiting.length}
			<form class="retry" method="POST" action="?/retry" data-form="retry" use:enhance={write}>
				<button class="pc-btn" disabled={saving}><RefreshCw size={16} aria-hidden="true" />Retry now</button>
				<span class="pc-row__meta">They also retry on their own every 30 seconds, in order.</span>
			</form>
			{#if failedForm === 'retry'}<p class="pc-error" role="alert">{failure}</p>{/if}
		{/if}
	</section>

	<section aria-labelledby="review-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="review-h">To review</h2><span class="pc-sh__meta">{review.length}</span></div>
		<ul class="pc-card is-flush pc-list">
			{#each review as item (item.id)}
				<li class="pc-row entry" data-review>
					<span class="pc-row__body">
						<span class="pc-row__title">{describe(item)}</span>
						<span class="pc-row__meta">{day(item)} · {item.outcomeUnknown ? 'sent, but never confirmed' : 'your budget refused it'}</span>
						{#if item.reason && reasonText[item.reason]}<span class="reason">{reasonText[item.reason]}</span>{/if}
						{#if problemOf(item) && !(item.reason && reasonText[item.reason] && problemOf(item)?.startsWith(reasonText[item.reason].slice(0, -1)))}<span class="reason quiet">{problemOf(item)}</span>{/if}
						{#if followedText(item)}<span class="pc-row__meta">{followedText(item)}</span>{/if}
						<span class="pc-row__meta">{item.outcomeUnknown
								? "It may already be saved, and won't be sent again. Check your budget before you discard it or make the change again."
								: "It won't be sent again. Discard it, and make the change again if you still want it."}</span>
					</span>
					{@render discard(item)}
					{@render problem(item)}
				</li>
			{:else}
				<li class="pc-row"><span class="pc-row__meta">Nothing to review.</span></li>
			{/each}
		</ul>
	</section>

	{#if discarded.length}
		<details class="discarded">
			<summary class="pc-sh__title">Discarded ({discarded.length})</summary>
			<ul class="pc-card is-flush pc-list">
				{#each discarded as item (item.id)}
					<li class="pc-row entry">
						<span class="pc-row__body"><span class="pc-row__title">{describe(item)}</span><span class="pc-row__meta">{day(item)} · discarded</span></span>
						<form method="POST" action="?/restore" data-form={`item:${item.id}`} use:enhance={write}>
							<input type="hidden" name="id" value={item.id} />
							<button class="pc-btn pc-btn--sm" disabled={saving} aria-label={`Restore ${describe(item)}`}>Restore</button>
						</form>
						{@render problem(item)}
					</li>
				{/each}
			</ul>
		</details>
	{/if}
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.intro + .pc-callout {
		margin-top: var(--space-2);
	}
	.entry {
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.entry .pc-row__body {
		flex: 1 1 12rem;
	}
	.reason {
		display: block;
		margin-top: 2px;
		font-weight: 600;
		color: var(--accent);
	}
	.reason.quiet {
		font-weight: 450;
		color: var(--ink-2);
	}
	.complete {
		flex-basis: 100%;
		min-width: 0;
		order: 3;
	}
	.complete > summary {
		list-style: none;
		width: fit-content;
	}
	.complete[open] > summary {
		display: none;
	}
	.fields {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
	}
	.retry {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	.discarded {
		margin-top: var(--space-5);
	}
	.discarded > summary {
		min-height: var(--tap);
		display: flex;
		align-items: center;
		cursor: pointer;
	}
	.pc-error {
		flex-basis: 100%;
	}
</style>
