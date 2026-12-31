<script lang="ts">
	import { BookOpen } from '@lucide/svelte';
	import type { RecipeSource } from '#lib/server/recipes.js';
	import type { Changes } from './changes.svelte.js';
	import GetData from './GetData.svelte';

	/** Until the recipe library is here there are three dishes to choose from, and this says so. */
	let { source, requestId, changes }: { source: NonNullable<RecipeSource>; requestId: string; changes: Changes } = $props();
	const running = $derived(source.status === 'running');
</script>

<GetData
	id="more-recipes"
	icon={BookOpen}
	title={running ? 'Getting recipes' : 'Only a few recipes here'}
	{running}
	done={source.done}
	total={source.total}
	action="/food/dinners?/recipes"
	button="Get the recipes"
	{requestId}
	{changes}
>
	{#if running}{source.total ? `${source.done ?? 0} of ${source.total} parts.` : 'It takes a few minutes.'} You can go on meanwhile.
	{:else}{source.status === 'failed' ? "TheMealDB couldn't be reached last time. " : ''}TheMealDB has hundreds more, free for personal use. Variety starts there.{/if}
</GetData>
