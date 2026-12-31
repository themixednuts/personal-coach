<script lang="ts">
	/**
	 * Train · What the plan looks at: every input with what is known, what today's workout does
	 * because of it, and what more of it would do. Then each rule with what it is based on.
	 */
	import { ChevronRight } from '@lucide/svelte';
	import type { PlanBasis } from '#lib/server/plan.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();

	const groups = [
		{ from: 'owner', title: 'What you log and answer' },
		{ from: 'appleHealth', title: 'From Apple Health' }
	] as const;
	const uses: Record<PlanBasis['looks'][number]['uses'], string> = {
		changes: 'Changes workouts',
		asks: 'Only asks',
		nothing: 'Changes nothing'
	};
	const backing = [
		{ id: 'studies', title: 'Tested in studies' },
		{ id: 'partly', title: 'Partly tested' },
		{ id: 'practice', title: "Coaches' practice, no trial found" }
	] as const;
</script>

<svelte:head><title>What the plan looks at · Train</title></svelte:head>

<div class="page basis">
	<PageHeader title="What the plan looks at" back={{ href: '/train', label: 'Train' }} />
	<p class="pc-section-note">Fixed rules make each workout. You can say no to every change, and an open workout never changes by itself.</p>

	{#each groups as group (group.from)}
		<section aria-labelledby="{group.from}-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="{group.from}-h">{group.title}</h2></div>
			<ul class="pc-card is-flush pc-list">
				{#each data.looks.filter((look) => look.from === group.from) as look (look.id)}
					<li class="look">
						<div class="head">
							<h3 class="pc-headline">{look.title}</h3>
							<span class="pc-pill" class:pc-pill--done={look.uses === 'changes'} class:pc-pill--soon={look.uses === 'asks'}>{uses[look.uses]}</span>
						</div>
						{#if look.found}
							<p class="found">{look.found}</p>
						{:else if look.uses !== 'nothing' || look.more}
							<p class="found none">Nothing yet.</p>
						{/if}
						{#each look.now as text (text)}<p><b>In today's plan:</b> {text}</p>{/each}
						<p class="does">{look.does}</p>
						{#if look.more}<p class="does"><b>With more:</b> {look.more}</p>{/if}
					</li>
				{/each}
			</ul>
		</section>
	{/each}

	<nav class="pc-card is-flush links" aria-label="Where to change it">
		<a class="pc-row" href="/train/plan"><span class="pc-row__body"><span class="pc-row__title">My plan</span><span class="pc-row__sub">Goal, days, places, limits</span></span><ChevronRight class="pc-row__chev" size={18} aria-hidden="true" /></a>
		<a class="pc-row" href="/train/health"><span class="pc-row__body"><span class="pc-row__title">Health</span><span class="pc-row__sub">Every day from Apple Health</span></span><ChevronRight class="pc-row__chev" size={18} aria-hidden="true" /></a>
	</nav>

	<section aria-labelledby="rules-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="rules-h">What the rules are based on</h2></div>
		<div class="pc-card rules">
			{#each backing as { id, title } (id)}
				<h3 class="pc-headline">{title}</h3>
				<ul>
					{#each data.rules.filter((rule) => rule.backing === id) as rule (rule.text)}
						<li>
							{rule.text}
							{#if rule.papers.length}
								<div class="papers">
									{#each rule.papers as paper (paper.url)}<a href={paper.url} rel="noreferrer">{paper.name}</a>{/each}
								</div>
							{/if}
						</li>
					{/each}
				</ul>
			{/each}
		</div>
	</section>
</div>

<style>
	.basis {
		max-width: 42rem;
	}
	.look {
		padding: var(--space-4);
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-1) var(--space-3);
	}
	.look p {
		margin: var(--space-1) 0 0;
		font-size: 15px;
		line-height: 21px;
	}
	.look .found {
		font-weight: 600;
	}
	.look .none,
	.look .does {
		color: var(--ink-2);
	}
	.look .none {
		font-weight: 400;
	}
	.look .does {
		font-size: 14px;
		line-height: 20px;
	}
	.links {
		margin-top: var(--space-6);
	}
	.rules h3:not(:first-child) {
		margin-top: var(--space-5);
	}
	.rules ul {
		margin: var(--space-1) 0 0;
		padding: 0;
		list-style: none;
		font-size: 14px;
		line-height: 20px;
	}
	.rules li {
		padding-block: var(--space-2);
	}
	.rules li + li {
		border-top: 1px solid var(--hairline);
	}
	.papers {
		display: flex;
		flex-wrap: wrap;
		column-gap: var(--space-4);
		margin-bottom: calc(-1 * var(--space-2));
	}
	.rules a {
		display: inline-flex;
		align-items: center;
		min-height: var(--tap);
		color: var(--done);
		font-weight: 600;
	}
</style>
