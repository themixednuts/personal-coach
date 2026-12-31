<script lang="ts">
	import { Plus } from '@lucide/svelte';
	import LoggedSets from '#lib/fitness/LoggedSets.svelte';
	import StopNote from '#lib/fitness/StopNote.svelte';
	import LockScreen from './LockScreen.svelte';
	import type { Workout } from './workout.svelte.js';

	/** Under the sets: what changes the workout itself, and what was done outside its plan. */
	let { w }: { w: Workout } = $props();
</script>

<div class="pc-actions flow">
	<a
		class="pc-btn"
		href="{w.url}&picker=add#exercise-picker"
		data-about="add"><Plus size={16} aria-hidden="true" />Add exercise</a
	>
	{#if !w.allDone}<a class="pc-btn" href="#finish-workout">Finish</a>{/if}
</div>
<StopNote />
{#if w.data.takenOut.length}
	<div class="pc-sh"><h2 class="pc-sh__title">Also done</h2></div>
	<LoggedSets moves={w.data.takenOut} unit={w.unit} edit={{ href: w.setHref, open: w.openLogged }} />
{/if}
{#if w.running}<LockScreen {w} />{/if}

<style>
	.flow {
		margin-top: var(--space-4);
	}
</style>
