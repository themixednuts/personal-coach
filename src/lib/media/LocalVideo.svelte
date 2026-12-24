<script lang="ts">
	import { Video } from '@lucide/svelte';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { clipTypes, fileDate, fileType, fileUrl, limits, probeDuration, removeMedia, restoreMedia, upload, type MediaItem } from './api';
	import { clock, shortDate } from './time';

	type Props = {
		title: string;
		level?: 2 | 3 | 4;
		hint?: string;
		/** Saved clips from the server, newest first. */
		clips: readonly MediaItem[];
		/** When false the clip is paused (e.g. its step is no longer on screen). */
		active?: boolean;
		/** Show start/end marks and a locally calculated duration. */
		timing?: boolean;
		/** Called with elapsed seconds when accepted, or null when the measurement is cleared. */
		onduration?: (seconds: number | null) => void;
	};

	let { title, level = 3, hint, clips, active = true, timing = false, onduration }: Props = $props();

	const uid = $props.id();

	type Pending = { status: 'saving' | 'failed'; name: string; reason: string; progress: number };

	let chosen = $state<string | null>(null);
	let pending = $state<Pending | null>(null);
	let playback = $state<Record<string, 'ready' | 'unavailable'>>({});
	let length = $state(0);
	let video = $state<HTMLVideoElement>();

	let start = $state<number | null>(null);
	let end = $state<number | null>(null);
	let note = $state('');

	const current = $derived(clips.find((clip) => clip.id === chosen) ?? clips[0]);
	const status = $derived(pending ? pending.status : current ? (playback[current.id] ?? 'loading') : 'empty');
	const name = $derived(pending?.name ?? current?.label ?? 'Clip');

	$effect(() => {
		if (!active) video?.pause();
	});

	// A server-rendered clip can finish loading metadata before hydration attaches handlers.
	$effect(() => {
		if (!current || !video) return;
		if (video.error) failed(current.id);
		else if (video.readyState >= HTMLMediaElement.HAVE_METADATA) loaded(current.id);
	});

	const span = $derived(start !== null && end !== null ? end - start : null);

	function resetMarks() {
		start = null;
		end = null;
		note = '';
		onduration?.(null);
	}

	function select(id: string) {
		video?.pause();
		chosen = id;
		length = 0;
		resetMarks();
	}

	async function choose(event: Event & { currentTarget: HTMLInputElement }) {
		const input = event.currentTarget;
		const file = input.files?.[0];
		input.value = '';
		if (!file) return;
		video?.pause();
		resetMarks();
		const type = fileType(file);

		// canPlayType under-reports (e.g. .mov in Chrome), so only the server's type list is
		// checked here; the element's error event decides what plays.
		if (!clipTypes.includes(type)) {
			pending = { status: 'failed', name: file.name, reason: 'Not a video file. Choose MP4 or WebM.', progress: 0 };
			return;
		}
		if (file.size > limits.clip) {
			pending = { status: 'failed', name: file.name, reason: 'Clips can be up to 1 GB.', progress: 0 };
			return;
		}
		pending = { status: 'saving', name: file.name, reason: '', progress: 0 };
		try {
			const durationMs = await probeDuration(file);
			const item = await upload(file, { kind: 'clip', type, takenOn: fileDate(file), label: file.name, durationMs }, (progress) => {
				if (pending) pending.progress = progress;
			});
			select(item.id);
			await refreshQuietly('all');
			pending = null;
			note = `${file.name} saved.`;
		} catch (error) {
			pending = {
				status: 'failed',
				name: file.name,
				reason: error instanceof Error ? error.message : 'Try again.',
				progress: 0
			};
		}
	}

	function loaded(id: string) {
		playback[id] = 'ready';
		length = video?.duration ?? 0;
	}

	function failed(id: string) {
		playback[id] = 'unavailable';
	}

	async function restore(id: string) {
		if (!(await restoreMedia(id))) {
			showToast("Couldn't restore clip. Try again.");
			return;
		}
		select(id);
		await refreshQuietly('all');
		note = 'Clip restored.';
	}

	async function remove() {
		if (pending?.status === 'failed') {
			pending = null;
			return;
		}
		const clip = current;
		if (!clip) return;
		video?.pause();
		if (!(await removeMedia(clip.id))) {
			showToast("Couldn't remove clip. Try again.");
			return;
		}
		if (chosen === clip.id) chosen = null;
		length = 0;
		resetMarks();
		await refreshQuietly('all');
		note = 'Clip removed.';
		showToast('Clip removed.', { label: 'Undo', run: () => void restore(clip.id) });
	}

	function mark(which: 'start' | 'end') {
		if (!video) return;
		video.pause();
		const t = video.currentTime;
		if (which === 'start') start = t;
		else end = t;
		onduration?.(null);
		note = `${which === 'start' ? 'Start' : 'End'} marked at ${clock(t, true)}.`;
	}

	function accept() {
		if (span === null || span <= 0) return;
		onduration?.(span);
		note = `Used ${clock(span, true)}.`;
	}

	function skip() {
		resetMarks();
		note = 'Timing cleared.';
	}

	const known = (clip: MediaItem) =>
		[clip.label, clip.takenOn ? shortDate(clip.takenOn) : null].filter(Boolean).join(' · ');
	/** In the list of clips: what is known about one, else its place in the list. */
	const optionLabel = (clip: MediaItem, index: number) => known(clip) || `Clip ${index + 1} of ${clips.length}`;

	const seconds = $derived(length && Number.isFinite(length) ? length : (current?.durationMs ?? 0) / 1000);
	const about = $derived(current ? [known(current), seconds ? clock(seconds) : null].filter(Boolean).join(' · ') : '');
</script>

<section class="local-video" aria-labelledby="{uid}-title">
	<svelte:element this={`h${level}`} id="{uid}-title" class="title">{title}</svelte:element>
	{#if hint}<p class="muted hint">{hint}</p>{/if}

	<div class="stage" class:empty={status === 'empty' || status === 'saving' || status === 'failed'}>
		{#if pending?.status === 'saving'}
			<p class="placeholder dim">Saving…{#if pending.progress > 0}<br /><span class="muted">{Math.round(pending.progress * 100)}%</span>{/if}</p>
		{:else if pending?.status === 'failed'}
			<p class="placeholder dim"><strong>Couldn't save {pending.name}</strong><br />{pending.reason}</p>
		{:else if current && status === 'unavailable'}
			<p class="placeholder"><strong>Couldn't play {name}</strong><br />Try MP4 (H.264) or WebM.</p>
		{:else if current}
			{#key current.id}
				<!-- Clips are the user's own recordings; there is no caption track to offer. -->
				<!-- svelte-ignore a11y_media_has_caption -->
				<video
					bind:this={video}
					src={fileUrl(current)}
					controls
					playsinline
					preload="metadata"
					onloadedmetadata={() => loaded(current.id)}
					onerror={() => failed(current.id)}
					aria-label={`${title}: ${name}`}
				></video>
			{/key}
		{:else}
			<label class="pick" for="{uid}-file">
				<span class="pick-icon" aria-hidden="true"><Video size={22} /></span>
				<strong>Add clip</strong>
			</label>
		{/if}
	</div>

	<div class="controls">
		<input class="file-input" id="{uid}-file" type="file" accept="video/*" disabled={status === 'saving'} onchange={choose} />
		{#if status !== 'empty' && status !== 'saving'}
			<label class="pc-btn pc-btn--sm" for="{uid}-file">Replace</label>
			<button type="button" class="pc-btn pc-btn--sm pc-btn--plain" onclick={remove}>Remove</button>
		{/if}
	</div>
	<noscript><p class="muted meta">Adding clips requires JavaScript.</p></noscript>

	{#if clips.length > 1}
		<label class="row-field">
			<span>Show</span>
			<select value={current?.id ?? ''} onchange={(e) => select(e.currentTarget.value)}>
				{#each clips as clip, index (clip.id)}
					<option value={clip.id}>{optionLabel(clip, index)}</option>
				{/each}
			</select>
		</label>
	{/if}

	{#if status === 'ready' && current && about}<p class="muted meta">{about}</p>{/if}

	{#if timing && status === 'ready'}
		<fieldset class="timing">
			<legend>Interval</legend>
			<div class="marks">
				<button type="button" onclick={() => mark('start')}>
					{#if start !== null}Start {clock(start, true)}{:else}Mark start{/if}
				</button>
				<button type="button" onclick={() => mark('end')}>
					{#if end !== null}End {clock(end, true)}{:else}Mark end{/if}
				</button>
			</div>

			{#if span !== null}
				{#if span <= 0}
					<p class="muted">End is before start. Mark a later frame.</p>
				{:else}
					<p>
						<strong>{clock(span, true)}</strong>
						{#if span < 1}<span class="muted"> · under 1 s, check marks.</span>{/if}
					</p>
					<div class="marks">
						{#if onduration}
							<button type="button" class="pc-btn pc-btn--sm pc-btn--primary" onclick={accept}>Use timing</button>
						{/if}
						<button type="button" onclick={skip}>Clear</button>
					</div>
				{/if}
			{:else}
				<p class="muted">Pause and mark start, then end.</p>
			{/if}
		</fieldset>
	{/if}

	<p class="sr-only" role="status">
		{#if status === 'saving'}Saving {name}.{:else if status === 'failed'}Couldn't save {name}.{:else if status === 'unavailable'}Couldn't play {name}.{:else if status === 'ready'}{name} ready.{/if}
		{note}
	</p>
</section>

<style>
	.local-video {
		--lv-ink: var(--ink, #222b2a);
		--lv-muted: var(--ink-3, #515d56);
		--lv-line: var(--hairline, #d8dad2);
		--lv-accent: var(--done);

		display: grid;
		gap: 0.5rem;
		min-width: 0;
		color: var(--lv-ink);
		overflow-wrap: anywhere;
	}

	.title {
		margin: 0 0 var(--space-1) var(--space-1);
		font-size: 18px;
		font-weight: 700;
		line-height: 1.3;
	}

	p,
	fieldset {
		margin: 0;
	}

	.muted {
		color: var(--lv-muted);
	}

	.hint,
	.meta {
		font-size: 0.875rem;
	}

	.stage {
		aspect-ratio: 16 / 9;
		display: grid;
		place-items: center;
		background: #0b0b0d;
		border-radius: var(--radius-lg);
		overflow: hidden;
	}
	.stage.empty {
		background: var(--surface);
		box-shadow: none;
	}
	video {
		inline-size: 100%;
		block-size: 100%;
		background: #000;
	}
	.placeholder {
		padding: 1rem;
		text-align: center;
		font-size: 0.875rem;
		max-inline-size: 32ch;
		color: #fff;
	}
	.placeholder.dim {
		color: var(--lv-ink);
	}
	.pick {
		display: grid;
		justify-items: center;
		align-content: center;
		gap: var(--space-1);
		inline-size: 100%;
		block-size: 100%;
		font-size: 12px;
		cursor: pointer;
		transition: background-color var(--dur) var(--ease);
	}
	.pick:hover {
		background: var(--surface-2);
	}
	.pick-icon {
		display: grid;
		place-items: center;
		width: 3rem;
		height: 3rem;
		margin-bottom: var(--space-1);
		border-radius: 50%;
		background: var(--surface-2);
		color: var(--ink-2);
	}
	.controls,
	.marks {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.5rem;
	}
	.controls:has(.file-input:focus-visible) .pc-btn,
	.local-video:has(.file-input:focus-visible) .pick {
		outline: 2.5px solid var(--done);
		outline-offset: -2px;
	}
	.file-input {
		position: absolute;
		width: 1px;
		height: 1px;
		opacity: 0;
	}
	.row-field {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		min-height: 2.75rem;
		padding-inline: var(--space-3);
		border-radius: var(--radius-md);
		background: var(--surface);
		box-shadow: inset 0 0 0 1.5px var(--line);
		font-size: 14px;
	}
	.row-field span {
		color: var(--ink-3);
	}
	.row-field select {
		flex: 1;
		width: 0;
		min-width: 0;
		border: 0;
		background: transparent;
		color: var(--ink);
		font: inherit;
		text-align: end;
	}
	.row-field select:focus-visible {
		outline: none;
	}
	.row-field:has(select:focus-visible) {
		outline: 2.5px solid var(--done);
	}
	button:not(.pc-btn) {
		font: inherit;
		font-size: 0.875rem;
		color: inherit;
		background: var(--surface-2);
		border: 0;
		border-radius: var(--radius-full);
		padding: 0 1rem;
		min-block-size: 2.5rem;
		cursor: pointer;
	}
	.timing {
		display: grid;
		gap: 0.5rem;
		padding: 0.75rem 0 0;
		border: 0;
		font-size: 0.9375rem;
	}

	legend {
		padding: 0;
		font-size: 0.875rem;
		font-weight: 600;
		float: left;
		inline-size: 100%;
	}

	legend + * {
		clear: both;
	}

	button:focus-visible,
	input:focus-visible,
	video:focus-visible {
		outline: 2px solid var(--lv-accent);
		outline-offset: 2px;
	}

	.sr-only {
		position: absolute;
		inline-size: 1px;
		block-size: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
</style>
