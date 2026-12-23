<script lang="ts">
	/**
	 * Settings › Budget: the connection to the owner's budget (ynab-rs). Each state says plainly
	 * what is known and what to do; no state shows a figure. Connecting sends the browser to the
	 * budget's own consent page; Personal Coach never sees a password or a token.
	 */
	import { enhance, type SubmitFunction } from '$app/forms';
	import { Landmark } from '@lucide/svelte';
	import { fullDate } from '#lib/dates.js';
	import { ago, gateTitle } from '#lib/money/labels.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const status = $derived(data.status);
	const key = $derived(!status.configured ? 'notConfigured' : status.status);
	const failed = (name: string) => (form && 'form' in form && form.form === name && 'message' in form ? String(form.message) : null);
	const chosen = $derived(new Set(status.groceryCategoryIds));
	const writable = $derived(status.scopes.includes('budget:write'));

	const saved: SubmitFunction = () => async ({ result, update }) => {
		await update({ reset: false });
		if (result.type === 'success' && result.data && 'message' in result.data) showToast(String(result.data.message));
	};

	const stateText: Record<string, string> = {
		connected: 'Connected',
		notConfigured: 'Not set up',
		notConnected: 'Not connected',
		budgetNotChosen: 'Connected · no budget chosen',
		reauthRequired: 'Expired',
		scopeInsufficient: 'Refused',
		maintenance: 'Updating',
		unreachable: 'Unreachable'
	};
	const since = $derived(status.connectedAt ? fullDate(status.connectedAt) : null);
	const waiting = $derived(status.outbox.needsDetails + status.outbox.waiting + status.outbox.review);
</script>

<svelte:head><title>Budget · Settings</title></svelte:head>

{#snippet connectButton(label: string)}
	<form method="POST" action="/more/budget/connect">
		<button class="pc-btn pc-btn--lg pc-btn--primary">{label}</button>
	</form>
	{#if data.connectError}<p class="error" role="alert">{data.connectError}</p>{/if}
{/snippet}

<div class="page narrow">
	<PageHeader title="Budget" back={{ href: '/more', label: 'Settings' }} />

	{#if data.connected && status.status === 'connected'}<p class="pc-callout connected" role="status">Connected to {status.budget?.name ?? 'your budget'}.</p>{/if}

	<section class="pc-card state" aria-labelledby="state-h" data-state={key}>
		<div class="head">
			<span class="pc-thumb is-sm"><Landmark size={20} aria-hidden="true" /></span>
			<div>
				<h2 class="pc-headline" id="state-h">{key === 'connected' ? (status.budget?.name ?? 'Your budget') : (gateTitle[key] ?? 'Budget')}</h2>
				<p class="pc-row__meta">{stateText[key] ?? key}{status.baseUrl ? ` · ${status.baseUrl}` : ''}</p>
			</div>
		</div>

		{#if status.message}<p class="pc-body">{status.message.replace(' in Settings › Budget', ' here')}</p>{/if}

		{#if key === 'connected'}
			<dl class="facts">
				<div><dt>Access</dt><dd>{status.canWrite ? 'Read and change' : writable ? 'Read only (your role)' : 'Read only'}</dd></div>
				{#if since}<div><dt>Connected</dt><dd>{since}</dd></div>{/if}
				{#if status.budget}<div><dt>Currency</dt><dd>{status.budget.currencyCode} · {status.budget.timeZone}</dd></div>{/if}
			</dl>
			{#if !status.canWrite}
				<p class="pc-row__meta">Changes you make in Money will be refused until you reconnect with permission to change the budget.</p>
				{@render connectButton('Reconnect to allow changes')}
			{/if}
		{:else if key === 'notConfigured'}
			<p class="pc-row__meta">Money shows nothing from your budget until then. Cash entries still work and are kept here.</p>
		{:else if key === 'notConnected'}
			{@render connectButton('Connect your budget')}
		{:else if key === 'reauthRequired' || key === 'scopeInsufficient'}
			{@render connectButton('Reconnect')}
		{:else if key === 'maintenance' || key === 'unreachable'}
			{#if status.checkedAt}<p class="pc-row__meta">Checked {ago(status.checkedAt)}.</p>{/if}
			<a class="pc-btn" href="?refresh=1">Check again</a>
		{/if}

		{#if status.budgets.length > 1 || key === 'budgetNotChosen'}
			<form class="choose" method="POST" action="?/choose" use:enhance={saved}>
				<fieldset>
					<legend class="pc-caption">{key === 'budgetNotChosen' ? 'Choose a budget' : 'Budget'}</legend>
					{#each status.budgets as budget (budget.budgetId)}
						<label class="pc-radio">
							<input type="radio" name="budgetId" value={budget.budgetId} checked={status.budget?.budgetId === budget.budgetId} />
							<span>{budget.name} <span class="pc-row__meta">· {budget.role} · {budget.currencyCode}</span></span>
						</label>
					{:else}
						<p class="pc-row__meta">Your budget lists no budgets for this sign-in.</p>
					{/each}
				</fieldset>
				{#if failed('choose')}<p class="error" role="alert">{failed('choose')}</p>{/if}
				{#if status.budgets.length}<button class="pc-btn">Use this budget</button>{/if}
			</form>
		{/if}
	</section>

	{#if waiting}
		<p class="pc-row__meta outbox">
			{waiting} {waiting === 1 ? 'change is' : 'changes are'} kept here{status.outbox.outcomeUnknown ? waiting === 1 ? ' until your budget confirms it; it may already be saved' : ' until your budget confirms them; some may already be saved' : ', not in your budget'}. <a href="/money/sync">Waiting to sync</a>
		</p>
	{/if}

	{#if data.categories}
		<section aria-labelledby="groceries-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="groceries-h">Grocery categories</h2><span class="pc-sh__meta">{chosen.size} chosen</span></div>
			<form class="pc-card stack" method="POST" action="?/groceries" use:enhance={saved}>
				<p class="pc-row__meta">Their spending shows on Today's grocery block, and their transactions come up in Log grocery prices.</p>
				{#each data.categories as group (group.group)}
					<fieldset>
						<legend class="pc-caption">{group.group}</legend>
						{#each group.categories as category (category.id)}
							<label class="pc-check-row"><input type="checkbox" name="categoryId" value={category.id} checked={chosen.has(category.id)} /> {category.name}</label>
						{/each}
					</fieldset>
				{/each}
				{#if failed('groceries')}<p class="error" role="alert">{failed('groceries')}</p>{/if}
				<button class="pc-btn">Save grocery categories</button>
			</form>
		</section>
	{/if}

	{#if status.configured && key !== 'notConnected'}
		<section aria-labelledby="disconnect-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="disconnect-h">Disconnect</h2></div>
			<div class="pc-card stack">
				<p class="pc-row__meta">
					Forgets this connection here. Changes waiting to sync stay and send after you reconnect. To revoke Personal Coach's access completely, use Sign-in &amp; recovery in your budget.
				</p>
				<details>
					<summary class="pc-btn">Disconnect…</summary>
					<form method="POST" action="?/disconnect">
						<button class="pc-btn pc-btn--accent">Disconnect your budget</button>
					</form>
				</details>
				{#if failed('disconnect')}<p class="error" role="alert">{failed('disconnect')}</p>{/if}
			</div>
		</section>
	{/if}
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	section + section,
	.state + * {
		margin-top: var(--space-4);
	}
	.connected {
		margin: 0 var(--space-1) var(--space-3);
	}
	.pc-check-row input {
		width: 20px;
		height: 20px;
		accent-color: var(--ink);
	}
	.state,
	.stack {
		display: grid;
		gap: var(--space-3);
	}
	.head {
		display: flex;
		gap: var(--space-3);
		align-items: center;
	}
	.head > div {
		min-width: 0;
	}
	.head .pc-row__meta {
		overflow-wrap: anywhere;
	}
	.facts div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-3);
		padding-block: var(--space-1);
	}
	.facts dt {
		color: var(--ink-2);
	}
	.facts dd {
		margin: 0;
		font-weight: 600;
		text-align: end;
	}
	fieldset {
		display: grid;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		border: 0;
	}
	.pc-check-row,
	.pc-radio {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--tap);
	}
	.choose {
		display: grid;
		gap: var(--space-3);
	}
	details > summary {
		list-style: none;
		width: fit-content;
	}
	details[open] > summary {
		display: none;
	}
	.outbox {
		margin-top: var(--space-3);
	}
	.error {
		color: var(--danger);
		font-weight: 600;
	}
</style>
