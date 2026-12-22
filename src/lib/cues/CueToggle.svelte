<script lang="ts">
	/**
	 * The one-tap speaker toggle for spoken cues (off by default). When this browser has no
	 * on-device voice it stays off and says why. The last spoken cue is mirrored to a polite live
	 * region. Without JavaScript nothing renders: cues need the page's timers.
	 */
	import { Volume2, VolumeX } from '@lucide/svelte';
	import { cues, setUpCues, toggleCues } from './speaker.svelte.js';

	let mounted = $state(false);
	$effect(() => {
		mounted = true;
		return setUpCues();
	});
</script>

{#if mounted && cues.available !== null}
	<button
		type="button"
		class="pc-iconbtn is-filled cues"
		class:on={cues.on}
		aria-pressed={cues.on}
		aria-disabled={cues.available ? undefined : 'true'}
		aria-label={cues.available ? 'Spoken cues' : `Spoken cues unavailable: ${cues.reason}`}
		title={cues.available ? (cues.on ? 'Spoken cues on' : 'Spoken cues off') : (cues.reason ?? '')}
		onclick={toggleCues}
	>
		{#if cues.on}<Volume2 size={20} aria-hidden="true" />{:else}<VolumeX size={20} aria-hidden="true" />{/if}
	</button>
	<p class="pc-sr" aria-live="polite">{cues.on ? cues.last : ''}</p>
{/if}

<style>
	.cues.on {
		background: var(--ink);
		color: var(--surface);
	}
	.cues[aria-disabled='true'] {
		opacity: 0.45;
		cursor: not-allowed;
	}
</style>
