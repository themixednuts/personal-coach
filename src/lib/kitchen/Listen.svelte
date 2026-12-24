<script lang="ts">
	/**
	 * "Next", "go back", "start the timer", with messy hands. One tap turns the microphone on, and it
	 * listens until it is turned off, the page is left or hidden. Short phrases go to the owner's own
	 * coach server, which answers with a command or nothing; longer talk never leaves the page. Only
	 * shown where voice works: Settings > Voice says why it doesn't.
	 */
	import { Mic } from '@lucide/svelte';
	import { onMount } from 'svelte';
	import type { CookCommand } from '#lib/server/voice.js';
	import { showToast } from '#lib/ui/toast.svelte.js';

	let {
		on = $bindable(false),
		deaf,
		oncommand
	}: {
		on?: boolean;
		/** The page itself is making a sound. */
		deaf: () => boolean;
		oncommand: (command: CookCommand) => void;
	} = $props();

	let ready = $state(false);
	let turningOn = false;
	let stop: (() => void) | null = null;

	onMount(() => {
		if (window.isSecureContext && 'mediaDevices' in navigator && typeof AudioWorkletNode !== 'undefined')
			void fetch('/api/voice/status', { headers: { accept: 'application/json' } })
				.then((response) => response.json())
				.then((mic: { state?: string }) => (ready = mic.state === 'ready'))
				.catch(() => {});
		const onhide = () => {
			if (document.visibilityState === 'hidden') off();
		};
		document.addEventListener('visibilitychange', onhide);
		return () => {
			document.removeEventListener('visibilitychange', onhide);
			off();
		};
	});

	function off(why?: string) {
		if (on && why) showToast(why);
		on = false;
		stop?.();
		stop = null;
	}

	/** One at a time, as the server takes them; of those that wait only the newest is still meant. */
	let sending = false;
	let next: Blob | null = null;
	async function onphrase(clip: Blob) {
		next = clip;
		if (sending) return;
		sending = true;
		while (next && on) {
			const body: Blob = next;
			next = null;
			const response = await fetch('/api/voice/transcribe?for=cook', { method: 'POST', headers: { 'content-type': 'audio/wav' }, body }).catch(() => null);
			const reply = (await response?.json().catch(() => null)) as { ok: boolean; command?: CookCommand | null; message?: string } | null;
			if (!on) break;
			if (reply?.ok && reply.command) oncommand(reply.command);
			// Busy or an unreadable clip: say it again. Anything else won't get better by itself.
			else if (!reply?.ok && response?.status !== 429 && response?.status !== 422) off(reply?.message ?? 'Can’t reach your coach server, so it stopped listening.');
		}
		sending = false;
	}

	async function press(event: MouseEvent) {
		// A real press only: an agent or script can't start the mic.
		if (!event.isTrusted || turningOn) return;
		if (on) return off();
		turningOn = true;
		try {
			const { listen } = await import('#lib/voice/recorder.js');
			stop = await listen(onphrase, deaf, () => off('The microphone was taken away, so it stopped listening.'));
			on = true;
		} catch {
			showToast('Microphone is blocked for this site. Allow it in the browser’s site settings.');
		}
		turningOn = false;
	}
</script>

{#if ready}
	<button type="button" class="pc-iconbtn is-filled mic" class:on aria-pressed={on} aria-label="Listen for next, go back, start timer and stop" onclick={press}><Mic size={20} aria-hidden="true" /></button>
{/if}

<style>
	.on {
		background: var(--accent);
		color: var(--on-accent);
	}
</style>
