<script lang="ts">
	import { enhance } from '$app/forms';
	import { BookOpen } from '@lucide/svelte';
	import type { RecipeSource } from '#lib/server/recipes.js';
	import type { Changes } from './changes.svelte.js';

	/** Until the recipe library is here there are three dishes to choose from, and this says so. */
	let { source, requestId, changes }: { source: NonNullable<RecipeSource>; requestId: string; changes: Changes } = $props();
	const running = $derived(source.status === 'running');
</script>

<section class="pc-card more" aria-labelledby="more-recipes">
	<BookOpen size={22} aria-hidden="true" />
	<div>
		<h2 class="pc-headline" id="more-recipes">{running ? 'Getting recipes' : 'Only a few recipes here'}</h2>
		<p>
			{#if running}{source.total ? `${source.done ?? 0} of ${source.total} parts.` : 'It takes a few minutes.'} You can go on meanwhile.
			{:else}{source.status === 'failed' ? "TheMealDB couldn't be reached last time. " : ''}TheMealDB has hundreds more, free for personal use. Variety starts there.{/if}
		</p>
		{#if !running}
			<form method="POST" action="/food/dinners?/recipes" use:enhance={changes.submit()}>
				<input type="hidden" name="requestId" value={requestId} />
				<button class="pc-btn pc-btn--sm pc-btn--primary">Get the recipes</button>
			</form>
		{/if}
	</div>
</section>

<style>
	.more {
		display: flex;
		gap: var(--space-3);
		margin-top: var(--space-4);
	}
	.more > :global(svg) {
		flex: none;
		margin-top: 2px;
		color: var(--ink-3);
	}
	p {
		margin: var(--space-1) 0 0;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	form {
		margin-top: var(--space-3);
	}
	button {
		min-height: var(--tap);
	}
</style>
