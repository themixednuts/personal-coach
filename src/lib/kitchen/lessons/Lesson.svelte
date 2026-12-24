<script lang="ts">
	/** One lesson's scenes and where its facts come from. The title belongs to whatever holds it. */
	import Cut from './Cut.svelte';
	import Dice from './Dice.svelte';
	import Done from './Done.svelte';
	import Heat from './Heat.svelte';
	import { lessons, type LessonId } from './index.js';
	import { rememberOpened } from '#lib/lessons/opened.js';
	import Sear from './Sear.svelte';
	import Simmer from './Simmer.svelte';

	let { id, level }: { id: LessonId; level: 2 | 3 } = $props();
	const Scenes = $derived({ heat: Heat, cut: Cut, done: Done, sear: Sear, dice: Dice, simmer: Simmer }[id]);
	const sources = $derived(lessons[id].sources);
	$effect(() => rememberOpened(id));
</script>

<div class="lesson">
	<Scenes {level} />
	<p class="pc-footnote">
		The pictures are drawings, not measurements. Your stove, pan and food will take their own time.
		Sources: {#each sources as s, i (s.url)}{i ? ', ' : ''}<a href={s.url} rel="noreferrer" target="_blank">{s.name}</a>{/each}.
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
