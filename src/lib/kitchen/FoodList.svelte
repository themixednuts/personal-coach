<script lang="ts">
	import { Wheat } from '@lucide/svelte';
	import type { FoodList } from '#lib/server/ingredients.js';
	import type { Changes } from './changes.svelte.js';
	import GetData from './GetData.svelte';

	/** Without the USDA foods nobody knows what is in a dish. One tap gets them. */
	let { list, requestId, changes }: { list: NonNullable<FoodList>; requestId: string; changes: Changes } = $props();
	const count = (n: number) => n.toLocaleString('en-US');
	const size = $derived(list.megabytes ? ` (${list.megabytes} MB)` : '');
</script>

<GetData
	id="food-list"
	icon={Wheat}
	title={list.running ? 'Getting the USDA food list' : "Protein isn't known yet"}
	running={list.running}
	done={list.done}
	total={list.total}
	action="/food/dinners?/foods"
	button="Get the food list{size}"
	{requestId}
	{changes}
>
	{#if list.running}{list.done && list.total ? `${count(list.done)} of about ${count(list.total)} foods.` : 'Downloading.'} You can go on meanwhile.
	{:else}{list.failed ? "The USDA couldn't be reached last time. " : ''}With the USDA food list, dishes show their protein and calories, and those that fit you come first. It is free and stays on your coach server.{/if}
</GetData>
