<script lang="ts">
	import { enhance } from '$app/forms';
	import { Check, Package } from '@lucide/svelte';
	import { untrack } from 'svelte';
	import { isoDay, monthDay } from '#lib/dates.js';
	import { amountText } from '#lib/kitchen/amounts.js';
	import { Changes, type Changed } from '#lib/kitchen/changes.svelte.js';
	import { due, isCounted, isGone, places } from '#lib/kitchen/shelf.js';
	import type { PantryItem } from '#lib/server/pantry.js';
	import { capital } from '#lib/text.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	/**
	 * Shelf check: one tap a batch. Rows stay where they are while the page is open, so nothing moves
	 * under the finger; what was seen today is done, whenever the check is picked up again.
	 */
	let { data }: PageProps = $props();
	const changes = new Changes();
	const seenToday = (item: PantryItem) =>
		isoDay(item.seenAt) === data.today;
	const here = $derived(data.items.filter((item) => item.location === data.place));
	const open = (items: readonly PantryItem[]) => items.filter((item) => !isGone(item) && !seenToday(item));

	const toCheck = () => ({ place: data.place, ids: open(here).map((item) => item.id) });
	let order = $state.raw(untrack(toCheck));
	$effect.pre(() => {
		if (order.place !== data.place) order = untrack(toCheck);
	});
	const rows = $derived(order.ids.flatMap((id) => data.items.find((item) => item.id === id) ?? []));
	/** What was said of a row since the page opened. */
	let said = $state<Record<string, { text: string; event: number | null }>>({});
	const say = (id: string) => ({ item }: Changed) => {
		if (item) said[id] = { text: isGone(item) ? 'None left' : `Now ${amountText(item)}`, event: item.lastEvent };
	};
	const done = $derived(here.filter((item) => !isGone(item) && seenToday(item) && !order.ids.includes(item.id)));
	const left = $derived(rows.filter((item) => !said[item.id]).length);
	const count = (place: string) => open(data.items.filter((item) => item.location === place)).length;
</script>

<svelte:head><title>Check shelves · Pantry</title></svelte:head>

<div class="page check">
	<PageHeader title="Check shelves" back={{ href: '/food/pantry', label: 'Pantry' }} />
	<nav class="pc-seg" aria-label="Shelf">
		{#each places as place (place.id)}
			<a href="?place={place.id}" aria-current={data.place === place.id ? 'page' : undefined} data-sveltekit-replacestate data-sveltekit-noscroll>{place.label}{#if count(place.id)}{' '}<span class="pc-num n">{count(place.id)}</span>{/if}</a>
		{/each}
	</nav>
	{#if rows.length}
		<p class="pc-section-note" role="status">{left ? `${left} to check, longest unseen first` : 'This shelf is checked.'}</p>
		<ul class="pc-card is-flush pc-list">
			{#each rows as item (item.id)}
				{@const now = said[item.id]}
				<li class="row" class:is-said={!!now}>
					<a class="what" href="/food/pantry/{encodeURIComponent(item.id)}">
						<span class="pc-row__title">{capital(item.name)}</span>
						<span class="pc-row__meta">{now ? now.text : capital([amountText(item), due(item, data.today)?.text, `seen ${monthDay(item.seenAt)}`].filter(Boolean).join(' · '))}</span>
					</a>
					{#if now}
						{#if now.event}
							<form method="POST" action="/food/pantry?/undo" use:enhance={changes.submit(() => { delete said[item.id]; })}>
								<button class="pc-btn pc-btn--sm" name="event" value={now.event} aria-label="Undo for {item.name}">Undo</button>
							</form>
						{/if}
					{:else}
						<form class="answers" method="POST" action="/food/pantry?/change" use:enhance={changes.submit(say(item.id))} aria-label={item.name}>
							<input type="hidden" name="id" value={item.id} />
							<input type="hidden" name="version" value={item.version} />
							<input type="hidden" name="have" value={item.quantity ?? ''} />
							<input type="hidden" name="requestId" value={data.requestId} />
							<button class="pc-btn" name="do" value="gone">Gone</button>
							{#if isCounted(item) && item.quantity! > 1}<button class="pc-btn" name="do" value="less">One less</button>
							{:else if item.quantity}<button class="pc-btn" name="do" value="half">Half</button>{/if}
							<button class="pc-btn pc-btn--primary" name="do" value="there">There</button>
						</form>
					{/if}
				</li>
			{/each}
		</ul>
	{:else}
		<div class="pc-empty none">
			<span class="pc-empty__icon">{#if done.length}<Check size={24} aria-hidden="true" />{:else}<Package size={24} aria-hidden="true" />{/if}</span>
			<p class="pc-empty__title">{done.length ? 'All checked today' : 'Nothing on this shelf'}</p>
		</div>
	{/if}
	{#if done.length}
		<details class="pc-card seen">
			<summary>Seen today <span class="pc-num">{done.length}</span></summary>
			<ul>{#each done as item (item.id)}<li><a href="/food/pantry/{encodeURIComponent(item.id)}">{capital(item.name)}</a> <span class="pc-row__meta">{amountText(item)}</span></li>{/each}</ul>
		</details>
	{/if}
</div>

<style>
	.check {
		max-width: 42rem;
	}
	.pc-seg a {
		text-decoration: none;
	}
	.pc-seg .n {
		color: var(--ink-3);
		font-size: 12px;
	}
	.pc-section-note {
		margin-block: var(--space-2);
	}
	.none {
		margin-top: var(--space-4);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2) var(--space-3);
		padding: var(--space-3) var(--space-4);
	}
	.what {
		flex: 1 1 10rem;
		align-content: center;
		min-height: 44px;
		min-width: 0;
		color: inherit;
		text-decoration: none;
	}
	.answers {
		display: flex;
		flex: 1 1 16rem;
		justify-content: flex-end;
		gap: var(--space-2);
	}
	.answers button {
		flex: 1 1 0;
		padding-inline: var(--space-2);
	}
	.is-said .pc-row__title {
		color: var(--ink-2);
	}
	.seen {
		margin-top: var(--space-4);
		padding-block: 0;
	}
	.seen li a {
		display: inline-block;
		min-height: 44px;
		align-content: center;
	}
	summary {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 52px;
		font-weight: 600;
	}
	.seen li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		min-height: var(--tap);
	}
	.seen a {
		color: inherit;
	}
</style>
