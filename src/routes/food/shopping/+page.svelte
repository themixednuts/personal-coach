<script lang="ts">
	import { onMount } from 'svelte';
	import { enhance } from '$app/forms';
	import { Check, CloudOff, ShoppingCart, Snowflake, X } from '@lucide/svelte';

	import { Changes, refreshKitchen, type Changed } from '#lib/kitchen/changes.svelte.js';
	import { byAisle, costLines, saidText, shopText, sizesNote } from '#lib/kitchen/groceries.js';
	import { Taps } from '#lib/kitchen/taps.svelte.js';
	import { capital } from '#lib/text.js';
	import { postAction, problemText } from '#lib/ui/action.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * What to buy, by aisle: for the dinners ahead, for recipes, what ran out and what was typed in.
	 * A tick anywhere on the line is one thumb's work, waits out a bad connection, and puts food away.
	 */
	let { data, form }: PageProps = $props();
	const changes = new Changes();
	const taps = new Taps();
	onMount(() => taps.start());
	type Line = PageProps['data']['lines'][number];
	const open = $derived(data.lines.filter((line) => !taps.isTicked(line)));
	const ticked = $derived(data.lines.filter(taps.isTicked));
	const groups = $derived(byAisle(open));
	const cost = $derived.by(() => {
		const paid = open.flatMap((line) => (line.purchase?.cents != null && line.purchase.paidOn ? [line.purchase] : []));
		const cents = paid.reduce((sum, one) => sum + (one.cents ?? 0), 0);
		const oldest = paid.map((one) => one.paidOn!).sort()[0] ?? null;
		return costLines({
			cost: { knownCents: paid.length ? cents : null, priced: paid.length, unpriced: open.length - paid.length, oldest },
			budgetLeftCents: data.budgetLeftCents
		});
	});
	const what = (line: Line) => {
		const dishes = line.dishes.length ? line.dishes : line.recipeName ? [line.recipeName] : [];
		if (dishes.length > 1) return `for ${dishes.length} dishes`;
		return dishes.length ? `for ${dishes[0]}` : line.reason === 'ranOut' ? 'ran out' : null;
	};
	const about = (line: Line) => {
		const { needs, paid } = shopText(line);
		return capital([needs, paid, what(line)].filter(Boolean).join(' · '));
	};
	const sizes = $derived(sizesNote(open));

	const say =
		(action: 'untick' | 'restore', id: string) =>
		({ message }: Changed) =>
			showToast(message || 'Saved.', {
				label: 'Undo',
				run: async () => {
					const result = await postAction(`/food/shopping?/${action}`, { id });
					const refreshed = await refreshKitchen();
					if (result.type !== 'success') showToast(problemText(result, refreshed, "Couldn't undo it. Try again."));
				}
			});
	/** With JavaScript a tick doesn't wait for the server. */
	const tap = (line: Line, to: boolean) => (event: SubmitEvent) => {
		event.preventDefault();
		taps.tap(line.id, to, line.goesTo);
	};
	let typed = $state('');
</script>

<svelte:head><title>Shopping list · Food</title></svelte:head>

{#snippet name(line: Line)}
	{@const { pick } = shopText(line)}
	<span class="pc-row__title">{capital(line.shown)}{#if pick}<span class="amount pc-num">{pick}</span>{/if}</span>
	{#if line.said}<span class="pc-row__meta">{saidText(line.said)}</span>{/if}
{/snippet}

<div class="page shopping">
	<PageHeader title="Shopping list" back={{ href: '/food/pantry', label: 'Pantry' }} />
	<form method="POST" action="?/add" use:enhance={changes.submit(() => { typed = ''; })}>
		<input type="hidden" name="requestId" value={data.requestId} />
		<div class="pc-field add">
			<label class="pc-sr" for="to-buy">Something to buy</label>
			<input id="to-buy" name="name" maxlength="120" autocomplete="off" enterkeyhint="done" placeholder="2 cans black beans" bind:value={typed} />
			<button class="pc-btn pc-btn--sm">Add</button>
		</div>
	</form>
	{#if form?.message ?? changes.problem}<p class="pc-error" role="alert">{form?.message ?? changes.problem}</p>{/if}
	<p class="waiting" role="status">
		{#if taps.lost && taps.count}<CloudOff size={14} aria-hidden="true" /> {taps.count === 1 ? '1 tick is' : `${taps.count} ticks are`} kept here until there is a connection.{/if}
	</p>

	{#each groups as group (group.aisle)}
		<section aria-labelledby="aisle-{group.aisle}">
			<h2 class="pc-caption aisle" id="aisle-{group.aisle}">{group.label}</h2>
			<ul class="pc-card is-flush pc-list lines">
				{#each group.lines as line (line.id)}
					<li class="line">
						<form method="POST" action="?/tick" onsubmit={tap(line, true)}>
							{#if line.goesTo}<input type="hidden" name="location" value={line.goesTo} />{/if}
							<button class="pc-row got" name="id" value={line.id} aria-label="Got {line.shown}{line.recipeName ? ` for ${line.recipeName}` : ''}">
								<span class="pc-radio"></span>
								<span class="pc-row__body">
									{@render name(line)}
									{#if about(line)}<span class="pc-row__meta">{about(line)}</span>{/if}
									{#if line.freeze}<span class="pc-row__meta cold"><Snowflake size={12} aria-hidden="true" /> Freeze what isn't cooked in 2 days</span>{/if}
								</span>
							</button>
						</form>
						<form method="POST" action="?/remove" use:enhance={changes.submit(say('restore', line.id))}>
							<button class="pc-iconbtn" name="id" value={line.id} aria-label="Take {line.shown} off the list"><X size={16} aria-hidden="true" /></button>
						</form>
					</li>
				{/each}
			</ul>
		</section>
	{:else}
		<div class="pc-empty none">
			<span class="pc-empty__icon"><ShoppingCart size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">{ticked.length ? 'All bought' : 'Nothing to buy'}</p>
			{#if !ticked.length}
				<p class="pc-empty__body">Type what you need, or let the dinners ahead say it.</p>
				<div class="pc-actions"><a class="pc-btn pc-btn--primary" href="/food/dinners">Look at dinners</a></div>
			{/if}
		</div>
	{/each}
	{#each cost as text (text)}<p class="pc-section-note">{text}</p>{/each}
	{#if sizes}<p class="pc-section-note">{sizes}</p>{/if}
	{#if open.some((line) => line.goesTo)}<p class="pc-section-note">Food you tick goes into your kitchen.</p>{/if}

	{#if ticked.length}
		<section aria-labelledby="got-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="got-h">Bought</h2><span class="pc-sh__meta">last 24 hours</span></div>
			<ul class="pc-card is-flush pc-list lines">
				{#each ticked as line (line.id)}
					<li class="line">
						<form method="POST" action="?/untick" onsubmit={tap(line, false)}>
							<button class="pc-row is-done got" name="id" value={line.id} aria-label="Put {line.shown} back on the list">
								<span class="pc-radio is-on"><Check size={14} strokeWidth={3} aria-hidden="true" /></span>
								<span class="pc-row__body">{@render name(line)}</span>
							</button>
						</form>
						{#if line.tickedAt === null}<span class="pc-row__meta at">On its way</span>
						{:else if line.itemId && line.isIn}<a class="pc-btn pc-btn--sm pc-btn--plain" href="/food/pantry/{encodeURIComponent(line.itemId)}">In the {line.isIn}</a>
						{:else if !line.itemId}
							<form method="POST" action="?/putAway" use:enhance={changes.submit(say('untick', line.id))}>
								<input type="hidden" name="location" value={line.goesTo ?? 'pantry'} />
								<button class="pc-btn pc-btn--sm" name="id" value={line.id} aria-label="Put {line.shown} in the {line.goesTo ?? 'pantry'}">Put in {line.goesTo ?? 'pantry'}</button>
							</form>
						{/if}
					</li>
				{/each}
			</ul>
		</section>
	{/if}
</div>

<style>
	.shopping {
		max-width: 42rem;
	}
	.add input {
		text-align: start;
		font-size: 16px;
	}
	.aisle {
		margin: var(--space-4) var(--space-1) var(--space-2);
		color: var(--ink-2);
	}
	.line {
		display: flex;
		align-items: center;
		padding-right: var(--space-2);
	}
	.line > form:first-child {
		flex: 1;
		min-width: 0;
	}
	.got {
		min-height: 56px;
		padding-right: var(--space-2);
		cursor: pointer;
	}
	.got:hover {
		background: var(--surface-2);
	}
	.amount {
		white-space: nowrap;
		margin-left: var(--space-2);
		color: var(--ink-2);
	}
	.cold {
		color: var(--done);
	}
	.cold :global(svg),
	.waiting :global(svg) {
		display: inline;
		vertical-align: -2px;
	}
	.waiting {
		min-height: 18px;
		margin: var(--space-2) var(--space-1) 0;
		color: var(--ink-2);
		font-size: 13px;
		line-height: 18px;
		font-weight: 600;
	}
	.at {
		margin: 0 var(--space-2) 0 0;
	}
	.none {
		margin-top: var(--space-2);
	}
	.pc-error {
		padding-top: var(--space-2);
	}
</style>
