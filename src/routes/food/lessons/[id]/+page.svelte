<script lang="ts">
	import { lessons } from '#lib/kitchen/lessons/index.js';
	import Lesson from '#lib/kitchen/lessons/Lesson.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	const title = $derived(lessons[data.id].title);
</script>

<svelte:head><title>{title} · Cook</title></svelte:head>

<div class="page">
	<PageHeader {title} back={data.back} />
	<div class="lesson">{#key data.id}<Lesson id={data.id} level={2} />{/key}</div>
</div>

<style>
	.lesson {
		max-width: 34rem;
	}
	/* The still pictures sit side by side when there is room. */
	@media (scripting: none) {
		.lesson {
			max-width: none;
		}
	}
</style>