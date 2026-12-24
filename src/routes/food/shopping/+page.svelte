<script lang="ts">
	import { enhance } from '$app/forms';
	import { Check, ShoppingCart, X } from '@lucide/svelte';
	import { amountText } from '#lib/kitchen/amounts.js';
	import { Changes, refreshKitchen, type Changed } from '#lib/kitchen/changes.svelte.js';
	import { capital } from '#lib/text.js';
	import { postAction, problemText } from '#lib/ui/action.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/** What to buy: from recipes, what ran out, and what was typed in. A tick puts food away too. */
	let { data, form }: PageProps = $props();
	const changes = new Changes();
	type Line = PageProps['data']['lines'][number];
	const open = $derived(data.lines.filter((line) => line.tickedAt === null));
	const ticked = $derived(data.lines.filter((line) => line.tickedAt !== null));
	const about = (line: Line) =>
		capital(
			[line.recipeName ? `for ${line.recipeName}` : line.reason === 'ranOut' ? 'ran out' : null, line.goesTo ? `goes to the ${line.goesTo}` : null]
				.filter(Boolean)
				.join(' · ')
		);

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
	let typed = $state('');
</script>

<svelte:head><title>Shopping list · Food</title></svelte:head>

{#snippet what(line: Line)}
	<span class="pc-row__title">{capital(line.name)}{#if line.quantity !== null}<span class="amount pc-num">{amountText(line)}</span>{/if}</span>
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

	{#if open.length}
		<ul class="pc-card is-flush pc-list lines">
			{#each open as line (line.id)}
				<li class="pc-row">
					<form method="POST" action="?/tick" use:enhance={changes.submit(say('untick', line.id))}>
						{#if line.goesTo}<input type="hidden" name="location" value={line.goesTo} />{/if}
						<button class="tick" name="id" value={line.id} aria-label="Got {line.name}{line.recipeName ? ` for ${line.recipeName}` : ''}"><span class="pc-radio"></span></button>
					</form>
					<span class="pc-row__body">
						{@render what(line)}
						{#if about(line)}<span class="pc-row__meta">{about(line)}</span>{/if}
					</span>
					<form method="POST" action="?/remove" use:enhance={changes.submit(say('restore', line.id))}>
						<button class="pc-iconbtn is-sm" name="id" value={line.id} aria-label="Take {line.name} off the list"><X size={16} aria-hidden="true" /></button>
					</form>
				</li>
			{/each}
		</ul>
	{:else}
		<div class="pc-empty none">
			<span class="pc-empty__icon"><ShoppingCart size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">{ticked.length ? 'All bought' : 'Nothing to buy'}</p>
			{#if !ticked.length}<p class="pc-empty__body">Type what you need, or let a recipe add what it is missing.</p>{/if}
		</div>
	{/if}

	{#if ticked.length}
		<section aria-labelledby="got-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="got-h">Bought</h2><span class="pc-sh__meta">last 24 hours</span></div>
			<ul class="pc-card is-flush pc-list lines">
				{#each ticked as line (line.id)}
					<li class="pc-row is-done">
						<form method="POST" action="?/untick" use:enhance={changes.submit()}>
							<button class="tick" name="id" value={line.id} aria-label="Put {line.name} back on the list"><span class="pc-radio is-on"><Check size={14} strokeWidth={3} aria-hidden="true" /></span></button>
						</form>
						<span class="pc-row__body">
							{@render what(line)}
							{#if line.itemId && line.isIn}<a class="pc-row__meta" href="/food/pantry/{encodeURIComponent(line.itemId)}">In the {line.isIn}</a>{/if}
						</span>
						{#if !line.itemId}
							<form method="POST" action="?/putAway" use:enhance={changes.submit(say('untick', line.id))}>
								<input type="hidden" name="location" value={line.goesTo ?? 'pantry'} />
								<button class="pc-btn pc-btn--sm" name="id" value={line.id} aria-label="Put {line.name} in the {line.goesTo ?? 'pantry'}">Put in {line.goesTo ?? 'pantry'}</button>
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
	.lines {
		margin-top: var(--space-4);
	}
	section .lines {
		margin-top: 0;
	}
	.lines .pc-row {
		padding-block: var(--space-2);
		padding-left: var(--space-2);
	}
	.tick {
		display: grid;
		place-items: center;
		width: var(--tap);
		height: var(--tap);
		padding: 0;
		border: 0;
		border-radius: var(--radius-full);
		background: none;
		color: inherit;
		cursor: pointer;
	}
	.tick:hover {
		background: var(--surface-2);
	}
	.amount {
		margin-left: var(--space-2);
		color: var(--ink-3);
		font-size: 14px;
	}
	a.pc-row__meta {
		width: fit-content;
	}
	.none {
		margin-top: var(--space-4);
	}
	.pc-error {
		padding-top: var(--space-2);
	}
</style>
