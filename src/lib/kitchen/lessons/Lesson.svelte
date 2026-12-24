<script lang="ts">
	import LessonBody from '#lib/lessons/LessonBody.svelte';
	import Cut from './Cut.svelte';
	import Dice from './Dice.svelte';
	import Done from './Done.svelte';
	import Heat from './Heat.svelte';
	import { lessons, type LessonId } from './index.js';
	import Sear from './Sear.svelte';
	import Simmer from './Simmer.svelte';

	let { id, level }: { id: LessonId; level: 2 | 3 } = $props();
	const Scenes = $derived({ heat: Heat, cut: Cut, done: Done, sear: Sear, dice: Dice, simmer: Simmer }[id]);
</script>

<LessonBody
	{id}
	note="The pictures are drawings, not measurements. Your stove, pan and food will take their own time."
	sources={lessons[id].sources}
>
	<Scenes {level} />
</LessonBody>
