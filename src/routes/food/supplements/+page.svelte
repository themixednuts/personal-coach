<script lang="ts">
	import { enhance } from '$app/forms';
	import { ChevronDown, ExternalLink, Plus } from '@lucide/svelte';
	import { fullDate } from '#lib/dates.js';
	import { known, overText, tested, waterText } from '#lib/supplements/known.js';
	import { saying } from '#lib/supplements/take.js';
	import TakeRow from '#lib/supplements/TakeRow.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { unfolded } from '#lib/ui/unfolded.js';
	import type { PageProps } from './$types.js';

	/** What the owner takes: add, change and log it, and what is known about the common ones. */
	let { data, form }: PageProps = $props();
	const items = $derived(data.taking.items);
	const { water, over } = $derived(data.taking);
	/** One answer is enough, however many tubs have creatine in them. */
	const creatine = $derived(items.filter((item) => item.holds.includes('creatine')));
	const said = $derived(creatine.find((item) => item.started));
	const here = '/food/supplements';
</script>

<svelte:head><title>Shakes & supplements · Food</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Shakes & supplements" back={{ href: '/food', label: 'Food' }} />

	{#if form?.message}<p class="pc-error" role="alert">{form.message}</p>{/if}
	{#if data.removed}
		<form class="pc-card undo-row" method="POST" action="?/restore" role="status" use:enhance={saying('It is back.', "Couldn't bring it back. Try again.")}>
			<span>Removed. What you logged stays in your diary.</span>
			<button class="pc-btn pc-btn--sm" name="id" value={data.removed}>Undo</button>
		</form>
	{/if}

	{#if items.length}
		<ul class="pc-card is-flush pc-list" aria-label="What you take">
			{#each items as item (item.id)}
				<TakeRow {item} from={here} numbers={!data.numbersOff} edit="{here}/{encodeURIComponent(item.id)}" />
			{/each}
		</ul>
	{:else}
		<p class="pc-callout">Add what you already take, and logging it is one tap. A shake counts in your diary with its protein; a supplement is only noted.</p>
	{/if}
	{#each over as substance (substance)}<p class="pc-section-note">{overText[substance]}</p>{/each}

	<div class="pc-actions">
		<a class="pc-btn" href="{here}/shake"><Plus size={18} aria-hidden="true" />Add a shake</a>
		<a class="pc-btn" href="{here}/supplement"><Plus size={18} aria-hidden="true" />Add a supplement</a>
	</div>

	{#if creatine.length}
		<section aria-labelledby="since-h">
			<h2 class="pc-sh" id="since-h">Creatine and your weight</h2>
			<div class="pc-card">
				{#if water}<p class="pc-callout">{waterText(water)}</p>{/if}
				{#if said?.started && !water}
					<p class="pc-callout">{said.started.when === 'before' ? 'You take it for over a month, so its water is in your weight already.' : `You said you started on ${fullDate(`${said.started.day}T12:00`)}.`}</p>
				{/if}
				<details {...unfolded(!said)}>
					<summary>{said ? 'Change when you started' : 'Since when do you take it?'}<ChevronDown size={18} aria-hidden="true" /></summary>
					<form class="since" method="POST" action="?/started" use:enhance={saying('Saved.', "Couldn't save that. Try again.")}>
						<input type="hidden" name="id" value={(said ?? creatine[0]).id} />
						<button class="pc-btn" name="when" value="before">Over a month</button>
						<button class="pc-btn" name="when" value="today">Starting today</button>
						<label class="pc-field"><span>Since</span><input type="date" name="day" max={data.today} /></label>
						<button class="pc-btn" name="when" value="day">Save day</button>
					</form>
				</details>
			</div>
		</section>
	{/if}

	<section aria-labelledby="known-h">
		<h2 class="pc-sh" id="known-h">What is known</h2>
		<div class="pc-card is-flush pc-list">
			{#each known as topic (topic.id)}
				<details class="topic">
					<summary>{topic.title}<ChevronDown size={18} aria-hidden="true" /></summary>
					<dl>
						{#each topic.facts as [name, fact] (name)}
							<div><dt>{name}</dt><dd>{fact}</dd></div>
						{/each}
					</dl>
					<h3 class="pc-caption">Sources</h3>
					<ul class="sources">
						{#each topic.sources as source (source.href)}
							<li><a href={source.href} rel="noreferrer">{source.name}<ExternalLink size={14} aria-hidden="true" /></a><span>{source.strength}</span></li>
						{/each}
					</ul>
				</details>
			{/each}
		</div>
		<p class="pc-section-note">{tested.text} <a href={tested.href} rel="noreferrer">{tested.source}</a>. Not medical advice.</p>
	</section>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.undo-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-3);
		padding-block: var(--space-2);
	}
	.pc-callout + .pc-callout,
	.pc-callout + details {
		margin-top: var(--space-2);
	}
	summary {
		display: flex;
		align-items: center;
		justify-content: space-between;
		min-height: var(--tap);
		font-weight: 600;
	}
	summary :global(svg) {
		flex: none;
		color: var(--ink-2);
	}
	details[open] > summary :global(svg) {
		transform: rotate(180deg);
	}
	.since {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		padding-top: var(--space-1);
	}
	.since .pc-field {
		flex: 1 1 15rem;
		min-width: 0;
	}
	.topic {
		padding: 0 var(--space-4);
	}
	.topic summary {
		min-height: 56px;
	}
	dl {
		display: grid;
		gap: var(--space-3);
		margin: 0 0 var(--space-4);
	}
	dt {
		color: var(--ink-2);
		font-size: 13px;
		line-height: 18px;
	}
	dd {
		margin: 0;
		font-size: 15px;
		line-height: 21px;
	}
	.sources {
		margin: var(--space-1) 0 var(--space-3);
	}
	/* The whole of it takes the tap: the name, and how strong it is under it. */
	.sources li {
		position: relative;
		min-height: var(--tap);
		padding-block: 6px;
	}
	.sources a::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.sources a {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		color: var(--done);
		font-size: 14px;
		font-weight: 600;
	}
	.sources span {
		display: block;
		color: var(--ink-2);
		font-size: 13px;
		line-height: 18px;
	}
	.pc-section-note a {
		color: var(--done);
	}
</style>
