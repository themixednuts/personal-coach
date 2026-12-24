<script lang="ts">
	/**
	 * A lesson over the cook step: the running timers stay in its head while it scrolls. The sheet
	 * is about the lesson's id, so Back, Forward and a reload keep the lesson as they do the step.
	 */
	import type { Snippet } from 'svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { lessons, type LessonId } from './index.js';
	import Lesson from './Lesson.svelte';

	let { id, bar }: { id: LessonId | null; bar: Snippet } = $props();
</script>

<Sheet id="cook-lesson" title={id ? lessons[id].title : 'Lesson'} wide {bar}>
	{#if id}{#key id}<Lesson {id} level={3} />{/key}{/if}
</Sheet>
