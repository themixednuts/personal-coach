<script lang="ts">
	/**
	 * The mic for "Tell the coach" (tech-design-voice §1.1). It only fills the text field; the
	 * owner still reads the proposal and confirms. When voice can't work the button is disabled
	 * (still focusable) and the reason is shown as text, before anyone speaks. Without JavaScript
	 * there is no mic, nor where the server has voice turned off (Settings > Voice says so). Tap to start, tap to stop, Escape cancels; 30 s at most.
	 */
	import { Mic, Square } from '@lucide/svelte';
	import type { Recording } from './recorder.js';
	import { MAX_SECONDS } from './wav.js';

	/** `parse` is the server's reading of the transcript (`/v1/coach/parse`), or null. */
	let {
		onTranscript,
		describedBy
	}: { onTranscript: (text: string, parse: unknown) => void; describedBy: string } = $props();

	let mounted = $state(false);
	let mic = $state<{ state: string; hint: string | null }>({ state: 'checking', hint: 'Checking voice…' });
	let recording = $state<Recording | null>(null);
	let elapsed = $state(0);
	let busy = $state(false);
	let note = $state<string | null>(null);

	async function check() {
		if (!window.isSecureContext) return (mic = { state: 'insecure', hint: 'Voice needs the HTTPS address (your Tailscale link).' });
		if (!navigator.mediaDevices?.getUserMedia || typeof AudioWorkletNode === 'undefined')
			return (mic = { state: 'unsupported', hint: "This browser can't record for voice." });
		const response = await fetch('/api/voice/status', { headers: { accept: 'application/json' } }).catch(() => null);
		mic = (await response?.json().catch(() => null)) ?? { state: 'unreachable', hint: "Can't reach your coach server." };
	}

	$effect(() => {
		mounted = true;
		void check();
	});

	$effect(() => {
		if (!recording) return;
		const tick = setInterval(() => (elapsed = recording?.elapsed() ?? 0), 250);
		const onKey = (event: KeyboardEvent) => {
			if (event.key === 'Escape') {
				recording?.cancel();
				recording = null;
				note = 'Cancelled. Nothing was sent.';
			}
		};
		window.addEventListener('keydown', onKey);
		return () => {
			clearInterval(tick);
			window.removeEventListener('keydown', onKey);
		};
	});

	async function stop() {
		const current = recording;
		recording = null;
		if (!current) return;
		busy = true;
		const clip = await current.stop();
		if (!clip) {
			busy = false;
			note = "Didn't catch that.";
			return;
		}
		const response = await fetch('/api/voice/transcribe', {
			method: 'POST',
			headers: { 'content-type': 'audio/wav' },
			body: clip
		}).catch(() => null);
		const reply = (await response?.json().catch(() => null)) as {
			ok: boolean;
			transcript?: string;
			parse?: unknown;
			message?: string;
		} | null;
		busy = false;
		if (!reply?.ok) note = reply?.message ?? "Can't reach your coach server.";
		else if (!reply.transcript?.trim()) note = "Didn't catch that.";
		else {
			note = null;
			onTranscript(reply.transcript.trim(), reply.parse ?? null);
		}
	}

	async function press(event: MouseEvent) {
		// A real press only: an agent or script can't start the mic.
		if (!event.isTrusted || busy) return;
		if (recording) return void stop();
		await check();
		if (mic.state !== 'ready') return;
		note = null;
		try {
			const { record } = await import('./recorder.js');
			recording = await record(() => void stop());
			elapsed = 0;
		} catch {
			mic = { state: 'blocked', hint: 'Microphone is blocked for this site. Allow it in the browser’s site settings.' };
		}
	}

	const ready = $derived(mic.state === 'ready');
	const left = $derived(Math.max(0, Math.ceil(MAX_SECONDS - elapsed)));
	const hint = $derived(
		recording ? (left <= 5 ? `${left} s left` : 'Listening… tap to stop, Escape cancels') : busy ? 'Transcribing…' : (note ?? mic.hint)
	);
</script>

{#if mounted && mic.state !== 'disabled'}
	<button
		type="button"
		class="pc-iconbtn is-filled mic"
		class:on={!!recording}
		aria-label={recording ? 'Stop recording' : 'Speak instead of typing'}
		aria-disabled={!ready && !recording ? 'true' : undefined}
		aria-describedby={describedBy}
		onclick={press}
	>
		{#if recording}<Square size={18} aria-hidden="true" />{:else}<Mic size={20} aria-hidden="true" />{/if}
	</button>
{/if}
<p class="pc-row__meta voice-hint" id={describedBy} aria-live="polite">
	{#if mounted}{mic.state === 'disabled' ? '' : (hint ?? '')}{:else}<noscript>Voice needs JavaScript.</noscript>{/if}
</p>

<style>
	.mic[aria-disabled='true'] {
		opacity: 0.45;
		cursor: not-allowed;
	}
	.mic.on {
		background: var(--accent);
		color: var(--on-accent);
	}
	.voice-hint {
		grid-column: 1 / -1;
		margin: 0;
		min-height: 1.2em;
	}
	.voice-hint:empty {
		display: none;
	}
</style>
