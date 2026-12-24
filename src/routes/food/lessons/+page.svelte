<script lang="ts">
	import { lessonIds, lessons } from '#lib/kitchen/lessons/index.js';
	import LessonThumb from '#lib/kitchen/lessons/LessonThumb.svelte';
	import LessonCards from '#lib/lessons/LessonCards.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	const cards = $derived(
		lessonIds.map((id) => ({
			id,
			href: `/food/lessons/${id}`,
			title: lessons[id].title,
			about: lessons[id].about,
			opened: data.opened.includes(id)
		}))
	);
</script>

<svelte:head><title>Cooking lessons · Food</title></svelte:head>

<div class="page">
	<PageHeader title="Cooking lessons" back={{ href: '/food/cook', label: 'Cook' }} />
	<LessonCards {cards}>{#snippet picture(id)}<LessonThumb {id} />{/snippet}</LessonCards>
</div>
