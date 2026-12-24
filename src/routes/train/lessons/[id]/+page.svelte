<script lang="ts">
	import { moveLessons } from '#lib/fitness/lessons/index.js';
	import Lesson from '#lib/fitness/lessons/Lesson.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	const title = $derived(moveLessons[data.id].title);
</script>

<svelte:head><title>{title} · Train</title></svelte:head>

<div class="page">
	<PageHeader {title} back={data.back} />
	<div class="lesson">{#key data.id}<Lesson id={data.id} level={2} />{/key}</div>
</div>

<style>
	.lesson {
		max-width: 64rem;
	}
</style>
