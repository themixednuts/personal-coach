<script lang="ts">
	import { moveLessonIds, moveLessons } from '#lib/fitness/lessons/index.js';
	import LessonThumb from '#lib/fitness/lessons/LessonThumb.svelte';
	import LessonCards from '#lib/lessons/LessonCards.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	const cards = $derived(
		moveLessonIds.map((id) => ({
			id,
			href: `/train/lessons/${id}`,
			title: moveLessons[id].title,
			about: moveLessons[id].about,
			opened: data.opened.includes(id)
		}))
	);
</script>

<svelte:head><title>Movement lessons · Train</title></svelte:head>

<div class="page">
	<PageHeader title="Movement lessons" back={{ href: '/train', label: 'Train' }} />
	<LessonCards {cards}>{#snippet picture(id)}<LessonThumb {id} />{/snippet}</LessonCards>
</div>
