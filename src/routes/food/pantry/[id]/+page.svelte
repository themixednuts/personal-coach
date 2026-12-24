<script lang="ts">
	import { enhance } from '$app/forms';
	import { goto } from '$app/navigation';
	import { CookingPot } from '@lucide/svelte';
	import { dayTime } from '#lib/dates.js';
	import { amountText } from '#lib/kitchen/amounts.js';
	import BatchControls from '#lib/kitchen/BatchControls.svelte';
	import { Changes, sayChange } from '#lib/kitchen/changes.svelte.js';
	import { eventText, leftText } from '#lib/kitchen/history.js';
	import { due, isGone, leftoverDays, placeLabel, totalText } from '#lib/kitchen/shelf.js';
	import type { PantryItem } from '#lib/server/pantry.js';
	import { capital } from '#lib/text.js';
	import { postAction, problemText } from '#lib/ui/action.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/** One food: each batch with everything about it, and its history with Undo on each line. */
	let { data, form }: PageProps = $props();
	const changes = new Changes();
	const item = $derived(data.item);
	const live = $derived(data.batches.filter((b) => !isGone(b) && b.deletedAt === null));
	const several = $derived(data.batches.length > 1);
	const dollars = (cents: number) => `$${(cents / 100).toFixed(2)}`;
	const facts = (batch: PantryItem) =>
		[amountText(batch), placeLabel(batch.location), due(batch, data.today)?.text].filter(Boolean).join(' · ');
	const which = $derived(new Map(data.batches.map((b, i) => [b.id, i + 1])));
	/** Added without an amount, so a price paid has nothing to be for. */
	const unmeasured = $derived(new Set(data.history.flatMap((line) => (line.kind === 'added' && line.after === null ? [line.itemId] : []))));
	/** The first lines of a long history; the rest on request. */
	let every = $state(false);
	const history = $derived(every ? data.history : data.history.slice(0, 12));

	async function remove(event: SubmitEvent, batch: PantryItem) {
		event.preventDefault();
		if (changes.busy) return;
		changes.busy = true;
		const result = await postAction('/food/pantry?/remove', { id: batch.id });
		changes.busy = false;
		if (result.type !== 'success') return showToast(problemText(result, false, "Couldn't remove it. Try again."));
		await goto('/food/pantry', { invalidateAll: true });
		showToast(`Removed ${batch.name}.`, {
			label: 'Undo',
			run: async () => {
				const back = await postAction('/food/pantry?/restore', { id: batch.id });
				if (back.type !== 'success') return showToast(problemText(back, false, "Couldn't bring it back. Try again."));
				await goto(`/food/pantry/${encodeURIComponent(batch.id)}`, { invalidateAll: true });
			}
		});
	}
</script>

<svelte:head><title>{capital(item.name)} · Pantry</title></svelte:head>

<div class="page food">
	<PageHeader title={capital(item.name)} subtitle={live.length ? capital(totalText(live)) : 'None left'} back={{ href: '/food/pantry', label: 'Pantry' }} />
	{#if form?.message}<p class="error" role="alert">{form.message}</p>{/if}

	<div class="pc-cols"><div>
	{#if item.cookId && live.length}
		{@const left = live[0]}
		<form class="pc-card eat" method="POST" action="?/eat" use:enhance={changes.submit()}>
			<input type="hidden" name="id" value={left.id} />
			<input type="hidden" name="requestId" value={data.requestId} />
			<div class="pc-field"><label for="servings">Servings eaten</label><input id="servings" class="pc-num" name="servings" inputmode="decimal" autocomplete="off" required defaultValue={left.quantity !== null && left.quantity < 1 ? left.quantity : 1} /></div>
			<button class="pc-btn pc-btn--lg pc-btn--primary">Log it</button>
		</form>
	{/if}
	{#each data.batches as batch, i (batch.id)}
		<section class="pc-card batch" aria-label={several ? `Batch ${i + 1}` : 'What there is'}>
			<h2 class="line">{several ? `${i + 1}. ` : ''}{capital(isGone(batch) ? 'none left' : facts(batch))}</h2>
			{#if batch.deletedAt}
				<form method="POST" action="/food/pantry?/restore" use:enhance={changes.submit()}>
					<p class="pc-section-note">Removed from the pantry.</p>
					<button class="pc-btn" name="id" value={batch.id}>Bring it back</button>
				</form>
			{:else}
				{#if isGone(batch) && !live.length && !batch.cookId}
					{#if data.listed}<p class="pc-section-note">On your shopping list.</p>{:else}
						<form method="POST" action="?/ranOut" use:enhance={changes.submit()}>
							<input type="hidden" name="requestId" value={data.requestId} />
							<button class="pc-btn" name="name" value={batch.name}>Add to shopping list</button>
						</form>
					{/if}
				{/if}
				<BatchControls item={batch} requestId={data.requestId} {changes} exact />
				<details>
					<summary>Name, dates and price</summary>
					{#key batch.version}
						<form class="details" method="POST" action="?/change" use:enhance={changes.submit()}>
							<input type="hidden" name="id" value={batch.id} />
							<input type="hidden" name="version" value={batch.version} />
							<div class="pc-fields">
								<label class="pc-field"><span>Name</span><input name="name" maxlength="80" required autocomplete="off" defaultValue={batch.name} /></label>
								<label class="pc-field"><span>Use by</span><input name="expiresOn" type="date" defaultValue={batch.expiresOn ?? ''} /></label>
								<label class="pc-field"><span>Opened</span><input name="openedOn" type="date" max={data.today} defaultValue={batch.openedOn ?? ''} /></label>
								{#if !batch.cookId}
									<div class="pc-field holds">
										<span aria-hidden="true">One holds</span>
										<input class="pc-num" name="eachAmount" inputmode="decimal" autocomplete="off" placeholder="400" aria-label="One holds, amount" defaultValue={batch.each?.amount ?? ''} />
										<input name="eachUnit" maxlength="20" autocomplete="off" placeholder="g" aria-label="One holds, unit" defaultValue={batch.each?.unit ?? ''} />
									</div>
								{/if}
							</div>
							<button class="pc-btn" name="do" value="details">Save</button>
						</form>
					{/key}
					{#if batch.price && !batch.price.deletedAt}
						<p class="pc-section-note">Paid {dollars(batch.price.cents)} for {amountText({ quantity: batch.price.amount, unit: batch.price.unit })}.</p>
					{:else if !batch.cookId && !unmeasured.has(batch.id)}
						<!-- Only a real price paid; it prices recipes that need this ingredient (Wave 2A). -->
						<form class="price" method="POST" action="?/price" use:enhance={changes.submit()}>
							<input type="hidden" name="id" value={batch.id} />
							<input type="hidden" name="requestId" value={data.requestId} />
							<label class="pc-field"><span>Price paid ($)</span><input class="pc-num" name="price" inputmode="decimal" autocomplete="off" required placeholder="1.29" /></label>
							<button class="pc-btn">Save price</button>
						</form>
					{/if}
					<form method="POST" action="/food/pantry?/remove" onsubmit={(event) => remove(event, batch)}>
						<button class="pc-btn remove" name="id" value={batch.id}>Added by mistake: remove</button>
					</form>
				</details>
			{/if}
		</section>
	{/each}
	{#if live.some((batch) => due(batch, data.today)?.estimated)}
		<p class="pc-footnote source">No date of its own. <a href={leftoverDays.href} rel="noreferrer">{leftoverDays.source}</a>: leftovers keep {leftoverDays.from} to {leftoverDays.to} days in the fridge.</p>
	{/if}
	{#if item.foodKey && !item.cookId && live.length}
		<a class="pc-btn cook" href="/food/cook?uses={encodeURIComponent(item.foodKey)}"><CookingPot size={16} aria-hidden="true" />Cook with it</a>
	{/if}
	</div><div>
	<section aria-labelledby="history-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="history-h">History</h2></div>
		<ul class="pc-card is-flush pc-list">
			{#each history as line (line.seq)}
				{@const left = leftText(line)}
				<li class="pc-row" class:undone={line.undone}>
					<span class="pc-row__body">
						<span class="pc-row__title">
							{#if line.cook}<a href="/food/recipes/{encodeURIComponent(line.cook.recipeId)}">{eventText(line)}</a>{:else}{eventText(line)}{/if}
						</span>
						<span class="pc-row__meta">{several ? `Batch ${which.get(line.itemId)} · ` : ''}{dayTime(line.createdAt)}{left ? ` · ${left}` : ''}{line.undone ? ' · undone' : ''}</span>
						{#if line.basis}<span class="pc-row__meta">{line.basis}</span>{/if}
					</span>
					{#if line.canUndo}
						<form method="POST" action="?/undo" use:enhance={changes.submit((changed) => sayChange({ message: changed.message }))}>
							<input type="hidden" name="requestId" value={data.requestId} />
							<button class="pc-btn pc-btn--sm" name="event" value={line.seq} aria-label="Undo: {eventText(line)}">Undo</button>
						</form>
					{/if}
				</li>
			{:else}
				<li class="pc-row"><span class="pc-row__meta">Nothing recorded yet.</span></li>
			{/each}
		</ul>
		{#if data.history.length > history.length}
			<button class="pc-btn older" type="button" onclick={() => (every = true)}>Show {data.history.length - history.length} older</button>
		{/if}
	</section>
	</div></div>
</div>

<style>
	.batch {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		margin-bottom: var(--space-3);
	}
	.line {
		font-size: 16px;
		line-height: 22px;
	}
	.eat,
	.details {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.eat {
		margin-bottom: var(--space-3);
	}
	summary {
		display: flex;
		align-items: center;
		min-height: var(--tap);
		color: var(--done);
		font-weight: 600;
	}
	.holds span {
		flex: 1;
	}
	.holds input {
		flex: 0 1 5rem;
		min-width: 0;
	}
	.price {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	.remove {
		margin-top: var(--space-3);
		color: var(--danger);
	}
	.cook,
	.older {
		width: 100%;
	}
	.older {
		margin-top: var(--space-3);
	}
	.source {
		padding: 0 var(--space-1) var(--space-3);
	}
	.source a,
	.pc-row__title a {
		color: inherit;
	}
	.undone .pc-row__title {
		color: var(--ink-3);
		text-decoration: line-through;
	}
	.error {
		padding-bottom: var(--space-3);
		color: var(--danger);
		font-size: 14px;
		font-weight: 600;
	}
</style>
