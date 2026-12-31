<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { Workout } from './workout.svelte.js';

	/** One change to the rest or the pause. Its buttons may name `seconds`. Works without JavaScript. */
	type Props = { w: Workout; change: Parameters<Workout['clock']>[0]; children: Snippet };
	let { w, change, children }: Props = $props();

	function onsubmit(event: SubmitEvent) {
		event.preventDefault();
		const { value } = (event.submitter as HTMLButtonElement | null) ?? { value: '' };
		if (change === 'ready') void w.ready();
		else void w.clock(change, value ? Number(value) : undefined);
	}
</script>

<form method="POST" action="?/clock&session={w.session.id}" {onsubmit}>
	<input type="hidden" name="workoutSessionId" value={w.session.id} />
	<input type="hidden" name="change" value={change} />
	<input type="hidden" name="exerciseId" value={w.block?.[0].exerciseId ?? ''} />
	{@render children()}
</form>

<style>
	form {
		display: contents;
	}
</style>
