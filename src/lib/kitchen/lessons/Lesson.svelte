<script lang="ts">
	/** One lesson's scenes and where its facts come from. The title belongs to whatever holds it. */
	import Dice from './Dice.svelte';
	import { lessons, type LessonId } from './index.js';
	import Sear from './Sear.svelte';
	import Simmer from './Simmer.svelte';

	let { id, level }: { id: LessonId; level: 2 | 3 } = $props();
	const Scenes = $derived({ sear: Sear, dice: Dice, simmer: Simmer }[id]);
	const sources = $derived(lessons[id].sources);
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
