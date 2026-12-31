<script lang="ts">
	import { enhance } from '$app/forms';
	import { ChevronRight, CookingPot, CupSoda, Salad, Soup, Utensils } from '@lucide/svelte';
	import { Changes } from '#lib/kitchen/changes.svelte.js';
	import FoodList from '#lib/kitchen/FoodList.svelte';
	import { takeAction, taking } from '#lib/supplements/take.js';
	import { capital } from '#lib/text.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	/**
	 * Food, right now: what is ready in the kitchen, the owner's own shakes and something quick to
	 * make, the best fit first, each with why. One tap logs it. It never says not to eat.
	 */
	let { data, form }: PageProps = $props();
	const changes = new Changes();
	type Offer = PageProps['data']['offers'][number];
	const icons = { leftovers: Soup, ready: Salad, shake: CupSoda, cook: CookingPot };
	const count = (n: number) => n.toLocaleString('en-US');

	const left = $derived.by(() => {
		const { proteinG, kcal, proteinAbout, kcalAbout } = data.left;
		const parts = [proteinG === null ? null : `${proteinAbout ? 'about ' : ''}${count(proteinG)} g protein`, kcal === null ? null : `${kcalAbout ? 'about ' : ''}${count(kcal)} kcal`].filter(Boolean);
		return parts.length ? `${parts.join(' and ')} left ${data.late ? 'before you sleep' : 'today'}` : null;
	});
	const moment = $derived([data.afterWorkout ? 'after your workout' : null, left].filter(Boolean).join(', '));
	const meta = (offer: Offer) =>
		[offer.portion, offer.kcal === null ? null : `${offer.about ? 'about ' : ''}${count(offer.kcal)} kcal`].filter(Boolean).join(' · ');
	const needs = ({ needs }: Offer) => (needs.length ? `You'd need ${needs.length > 1 ? `${needs.slice(0, -1).join(', ')} and ` : ''}${needs.at(-1)}` : null);
	const here = $derived(data.offers.filter((offer) => !offer.needs.length));
	const toBuy = $derived(data.offers.filter((offer) => offer.needs.length));
	const unknown = $derived(!data.numbersOff && data.foods);
</script>

<svelte:head><title>Eat now · Food</title></svelte:head>

{#snippet offerRow(offer: Offer)}
	{@const Icon = icons[offer.kind]}
	{@const recipe = offer.kind === 'cook'}
	<li class="offer">
		<span class="pc-thumb" aria-hidden="true">
			<Icon size={20} />
			{#if offer.imageUrl}<img src={offer.imageUrl} alt="" loading="lazy" decoding="async" onerror={(e) => e.currentTarget.remove()} />{/if}
		</span>
		<span class="pc-row__body">
			{#if recipe}<a class="pc-row__title dish" href="/food/recipes/{encodeURIComponent(offer.id)}">{offer.name}</a>
			{:else}<span class="pc-row__title">{capital(offer.name)}</span>{/if}
			{#if offer.why}<span class="pc-row__meta">{offer.why}</span>{/if}
			{#if meta(offer)}<span class="pc-row__meta">{capital(meta(offer))}</span>{/if}
			{#if needs(offer)}<span class="pc-row__meta">{needs(offer)}</span>{/if}
		</span>
		{#if recipe}
			<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
		{:else if offer.shake}
			<form method="POST" action={takeAction} use:enhance={taking()}>
				<input type="hidden" name="id" value={offer.id} />
				<input type="hidden" name="requestId" value={offer.shake.requestId} />
				<input type="hidden" name="seen" value={offer.shake.taken.length} />
				<input type="hidden" name="from" value="/food/now" />
				<button class="pc-btn log" aria-label="Log {offer.name}">Log</button>
			</form>
		{:else if offer.kind !== 'shake'}
			<form method="POST" action="?/eat" use:enhance={changes.submit()}>
				<input type="hidden" name="requestId" value={offer.requestId} />
				<button class="pc-btn log" name="id" value={offer.id} aria-label="Log {offer.name}{offer.portion ? `, ${offer.portion}` : ''}">Log</button>
			</form>
		{/if}
	</li>
{/snippet}

<div class="page narrow">
	<PageHeader title="Eat now" back={{ href: '/food', label: 'Diary' }} />
	{#if moment}<p class="moment pc-num">{capital(moment)}</p>{/if}
	{#if form?.message ?? changes.problem}<p class="pc-error" role="alert">{form?.message ?? changes.problem}</p>{/if}

	{#if here.length}
		<ul class="pc-card is-flush pc-list" aria-label="What you can eat now">
			{#each here as offer (offer.kind + offer.id)}{@render offerRow(offer)}{/each}
		</ul>
		<p class="pc-section-note">Log takes one serving out of your kitchen and puts it in your diary.</p>
	{:else}
		<div class="pc-empty">
			<span class="pc-empty__icon"><Utensils size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">Nothing ready to eat is written down</p>
			<p class="pc-empty__body">Put what you have in your kitchen, like yogurt, eggs or fruit, and it is offered here. So are leftovers and your own shakes.</p>
			<div class="pc-actions">
				<a class="pc-btn pc-btn--primary" href="/food/pantry">Add what's here</a>
				<a class="pc-btn" href="/food/supplements">Add a shake</a>
			</div>
		</div>
	{/if}

	{#if toBuy.length}
		<section aria-labelledby="quick-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="quick-h">Quick, if you have these</h2></div>
			<ul class="pc-card is-flush pc-list">
				{#each toBuy as offer (offer.kind + offer.id)}{@render offerRow(offer)}{/each}
			</ul>
		</section>
	{/if}

	<a class="else" href="/food#log-food">Log something else<ChevronRight size={16} aria-hidden="true" /></a>
	{#if unknown}<FoodList list={unknown} requestId={data.requestId} {changes} />{/if}
</div>

<style>
	.moment {
		margin: 0 var(--space-1) var(--space-3);
		color: var(--ink-2);
	}
	.offer {
		position: relative;
		display: flex;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
	}
	.offer .pc-row__body {
		flex: 1;
		min-width: 0;
	}
	.dish {
		color: inherit;
		text-decoration: none;
	}
	/* The whole row opens the recipe. */
	.dish::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.dish:hover {
		text-decoration: underline;
	}
	.log {
		min-height: var(--tap);
	}
	.else {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		width: fit-content;
		min-height: var(--tap);
		margin: var(--space-3) var(--space-1) 0;
		color: var(--done);
		font-weight: 600;
		text-decoration: none;
	}
</style>
