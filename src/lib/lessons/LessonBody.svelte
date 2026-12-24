<script lang="ts">
	/** A lesson's scenes, and where its facts come from. The title belongs to whatever holds it. */
	import type { Snippet } from 'svelte';
	import { rememberOpened } from './opened.js';

	let {
		id,
		note,
		sources,
		children
	}: {
		id: string;
		/** What the pictures can't tell about your own case. */
		note: string;
		sources: readonly { name: string; url: string }[];
		children: Snippet;
	} = $props();
	$effect(() => rememberOpened(id));
</script>

<div class="lesson">
	{@render children()}
	<p class="pc-footnote">
		{note} Sources: {#each sources as s, i (s.url)}{i ? ', ' : ''}<a href={s.url} rel="noreferrer" target="_blank">{s.name}</a>{/each}.
	</p>
</div>

<style>
	.lesson {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-4);
	}
	/* The grid spaces them. */
	.lesson :global(section) {
		margin-top: 0;
	}
	a {
		color: inherit;
		text-decoration: underline;
		text-underline-offset: 2px;
	}
</style>
