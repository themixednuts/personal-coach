<script lang="ts">
	import LessonBody from '#lib/lessons/LessonBody.svelte';
	import Brace from './Brace.svelte';
	import Hinge from './Hinge.svelte';
	import { moveLessons, type MoveLessonId } from './index.js';

	let { id, level }: { id: MoveLessonId; level: 2 | 3 } = $props();
	const Scenes = $derived({ hinge: Hinge, brace: Brace }[id]);
</script>

<LessonBody
	{id}
	note="The figure is a drawing, not a measure of your body. A stretch is fine. If anything hurts, stop."
	sources={moveLessons[id].sources}
>
	<Scenes {level} />
</LessonBody>
