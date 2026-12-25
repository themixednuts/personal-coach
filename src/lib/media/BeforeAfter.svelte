<script lang="ts">
	import { ImagePlus } from '@lucide/svelte';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import {
		fileDate,
		fileUrl,
		limits,
		photoTypes,
		prepareImage,
		removeMedia,
		restoreMedia,
		updateMedia,
		upload,
		type MediaItem
	} from './api';
	import { daysBetween, shortDate } from './time';

	type Props = {
		title: string;
		level?: 2 | 3 | 4;
		hint?: string;
		labels?: [string, string];
		/** Show a date field for each photo and the gap between them. */
		dated?: boolean;
		/** Saved photos from the server, newest first. */
		photos: readonly MediaItem[];
		/** Request ids for the no-JavaScript upload forms. */
		requestIds?: readonly [string, string];
	};

	let { title, level = 3, hint, labels = ['Before', 'After'], dated = false, photos, requestIds }: Props = $props();

	const uid = $props.id();
	const both01 = [0, 1] as const;

	type Pending = { status: 'saving' | 'failed'; name: string; reason: string; progress: number };

	let chosen = $state<[string | null, string | null]>([null, null]);
	let pending = $state<[Pending | null, Pending | null]>([null, null]);
	let drafts = $state(['', '']);
	let broken = $state<Record<string, true>>({});
	let hydrated = $state(false);
	let split = $state(50);
	let mode = $state<'slider' | 'side'>('slider');
	let announcement = $state('');

	$effect(() => {
		hydrated = true;
	});

	const dayOf = (photo: MediaItem) => photo.takenOn ?? photo.createdAt.slice(0, 10);
	const ordered = $derived(
		[...photos].sort((a, b) => dayOf(a).localeCompare(dayOf(b)) || Date.parse(a.createdAt) - Date.parse(b.createdAt))
	);
	// Without a choice, compare the earliest photo with the latest one.
	const shown = $derived(
		both01.map((i) => photos.find((photo) => photo.id === chosen[i]) ?? (i === 0 ? ordered[0] : ordered.length > 1 ? ordered.at(-1) : undefined))
	);

	// Same-day photos are numbered so the picker can tell them apart.
	const optionLabels = $derived.by(() => {
		const seen = new Map<string, number>();
		return new Map(
			ordered.map((photo) => {
				const text = `${photo.takenOn ? shortDate(photo.takenOn) : 'No date'}${photo.label ? ` · ${photo.label}` : ''}`;
				const count = (seen.get(text) ?? 0) + 1;
				seen.set(text, count);
				return [photo.id, count > 1 ? `${text} (${count})` : text];
			})
		);
	});

	async function choose(i: 0 | 1, event: Event & { currentTarget: HTMLInputElement }) {
		const input = event.currentTarget;
		const file = input.files?.[0];
		input.value = '';
		if (!file) return;
		const name = file.name;
		pending[i] = { status: 'saving', name, reason: '', progress: 0 };
		announcement = `Saving ${labels[i].toLowerCase()} photo.`;
		try {
			const { body, type } = await prepareImage(file);
			if (!photoTypes.includes(type)) throw new Error('Not a photo. Choose JPEG or PNG.');
			if (body.size > limits.photo) throw new Error('Photos can be up to 50 MB.');
			const takenOn = (dated && !shown[i] && drafts[i]) || fileDate(file);
			const item = await upload(body, { kind: 'photo', type, takenOn }, (progress) => {
				if (pending[i]) pending[i].progress = progress;
			});
			chosen[i] = item.id;
			drafts[i] = '';
			await refreshQuietly('all');
			pending[i] = null;
			announcement = `${labels[i]} photo saved.`;
		} catch (error) {
			pending[i] = {
				status: 'failed',
				name,
				reason: error instanceof Error ? error.message : 'Try again.',
				progress: 0
			};
			announcement = `Couldn't save ${labels[i].toLowerCase()} photo.`;
		}
	}

	async function redate(i: 0 | 1, value: string) {
		const photo = shown[i];
		if (!photo) {
			drafts[i] = value;
			return;
		}
		if (!(await updateMedia(photo.id, { takenOn: value || null }))) showToast("Couldn't save date. Try again.");
		await refreshQuietly('all');
	}

	async function restore(id: string, i: 0 | 1) {
		if (!(await restoreMedia(id))) {
			showToast("Couldn't restore photo. Try again.");
			return;
		}
		chosen[i] = id;
		await refreshQuietly('all');
		announcement = `${labels[i]} photo restored.`;
	}

	async function remove(i: 0 | 1) {
		if (pending[i]?.status === 'failed') {
			pending[i] = null;
			return;
		}
		const photo = shown[i];
		if (!photo) return;
		if (!(await removeMedia(photo.id))) {
			showToast("Couldn't remove photo. Try again.");
			return;
		}
		await refreshQuietly('all');
		announcement = `${labels[i]} photo removed.`;
		showToast('Photo removed.', { label: 'Undo', run: () => void restore(photo.id, i) });
	}

	function swap() {
		chosen = [shown[1]?.id ?? null, shown[0]?.id ?? null];
		announcement = 'Photos swapped.';
	}

	function alt(i: 0 | 1) {
		const date = shown[i]?.takenOn;
		return `${labels[i]} photo${date ? `, ${shortDate(date)}` : ''}`;
	}

	const visible = (photo: MediaItem | undefined) => photo !== undefined && !broken[photo.id];
	const both = $derived(!pending[0] && !pending[1] && visible(shown[0]) && visible(shown[1]));
	const gap = $derived(dated ? daysBetween(shown[0]?.takenOn ?? '', shown[1]?.takenOn ?? '') : null);
</script>

<section class="before-after" aria-labelledby="{uid}-title">
	<svelte:element this={`h${level}`} id="{uid}-title" class="title">{title}</svelte:element>
	{#if hint}<p class="muted hint">{hint}</p>{/if}

	<div class="slots">
		{#each both01 as n (n)}
			{@const photo = shown[n]}
			{@const job = pending[n]}
			<form method="POST" action="?/photo" enctype="multipart/form-data">
				<fieldset class="slot">
					<legend>{labels[n]}</legend>
					<div class="thumb" class:empty={Boolean(job) || !visible(photo)}>
						{#if job?.status === 'saving'}
							<p>Saving…{#if job.progress > 0}<br /><span class="muted">{Math.round(job.progress * 100)}%</span>{/if}</p>
						{:else if job?.status === 'failed'}
							<p><strong>Couldn't save {job.name}</strong><br />{job.reason}</p>
						{:else if photo && broken[photo.id]}
							<p><strong>Couldn't show this photo</strong><br />Try JPEG or PNG.</p>
						{:else if photo}
							<img src={fileUrl(photo)} alt={alt(n)} onerror={() => (broken[photo.id] = true)} />
						{:else}
							<label class="pick" for="{uid}-file-{n}">
								<span class="pick-icon" aria-hidden="true"><ImagePlus size={20} /></span>
								<strong>Add photo</strong>
							</label>
						{/if}
					</div>
					<input type="hidden" name="requestId" value={requestIds?.[n] ?? ''} />
					<input
						class="file-input"
						id="{uid}-file-{n}"
						name="file"
						type="file"
						accept="image/*"
						disabled={job?.status === 'saving'}
						onchange={(e) => choose(n, e)}
					/>
					{#if !hydrated}
						<button type="submit" class="pc-btn pc-btn--sm">Save</button>
					{:else if photo || job?.status === 'failed'}
						<label class="pc-btn pc-btn--sm" for="{uid}-file-{n}">Replace</label>
					{/if}
					{#if photos.length > 1 && hydrated}
						<label class="row-field">
							<span>Photo</span>
							<select value={photo?.id ?? ''} onchange={(e) => (chosen[n] = e.currentTarget.value || null)}>
								{#each ordered as option (option.id)}
									<option value={option.id}>{optionLabels.get(option.id)}</option>
								{/each}
							</select>
						</label>
					{/if}
					{#if dated}
						<label class="row-field">
							<span>Date</span>
							<input
								type="date"
								name="takenOn"
								value={photo ? (photo.takenOn ?? '') : drafts[n]}
								onchange={(e) => redate(n, e.currentTarget.value)}
							/>
						</label>
					{/if}
					{#if (photo || job?.status === 'failed') && hydrated && job?.status !== 'saving'}
						<button type="button" class="pc-btn pc-btn--sm pc-btn--plain" onclick={() => remove(n)} aria-label={`Remove ${labels[n].toLowerCase()} photo`}>Remove</button>
					{/if}
				</fieldset>
			</form>
		{/each}
	</div>

	{#if dated && gap !== null}
		<p class="gap">
			{#if gap > 0}
				{gap} {gap === 1 ? 'day' : 'days'} apart
				<span class="muted">· {shortDate(shown[0]?.takenOn ?? '')} → {shortDate(shown[1]?.takenOn ?? '')}</span>
			{:else if gap === 0}
				Same day.
			{:else}
				<span>{labels[1]} is earlier than {labels[0].toLowerCase()}.</span>
				<button type="button" onclick={swap}>Swap</button>
			{/if}
		</p>
	{/if}

	{#if both && shown[0] && shown[1]}
		<div class="compare">
			<fieldset class="mode">
				<legend class="sr-only">Comparison view</legend>
				<label><input type="radio" bind:group={mode} value="slider" /> Slider</label>
				<label><input type="radio" bind:group={mode} value="side" /> Side by side</label>
			</fieldset>

			{#if mode === 'slider'}
				<div class="stack" style:--split="{split}%">
					<img src={fileUrl(shown[0])} alt={alt(0)} />
					<img class="top" src={fileUrl(shown[1])} alt={alt(1)} />
					<span class="divider" aria-hidden="true"></span>
					<span class="tag start" aria-hidden="true">{labels[0]}</span>
					<span class="tag end" aria-hidden="true">{labels[1]}</span>
				</div>
				<label class="pc-labelled range">
					<span class="pc-sr">Comparison slider</span>
					<input
						type="range"
						min="0"
						max="100"
						step="1"
						bind:value={split}
						aria-valuetext={`${split}% ${labels[0].toLowerCase()}`}
					/>
				</label>
			{:else}
				<div class="side">
					{#each both01 as i (i)}
						{@const photo = shown[i]}
						{#if photo}
							<figure>
								<img src={fileUrl(photo)} alt={alt(i)} />
								<figcaption>
									{labels[i]}{#if photo.takenOn}<span class="muted"> · {shortDate(photo.takenOn)}</span>{/if}
								</figcaption>
							</figure>
						{/if}
					{/each}
				</div>
			{/if}
		</div>
	{:else}
		<p class="muted note">Add both photos to compare.</p>
	{/if}

	<p class="sr-only" role="status">{announcement}</p>
</section>

<style>
	.before-after {
		--ba-ink: var(--ink, #222b2a);
		--ba-muted: var(--ink-3, #515d56);
		--ba-line: var(--hairline, #d8dad2);
		--ba-accent: var(--done);

		display: grid;
		gap: 0.75rem;
		min-width: 0;
		color: var(--ba-ink);
		overflow-wrap: anywhere;
	}

	.title {
		margin: 0 0 var(--space-1) var(--space-1);
		font-size: 18px;
		font-weight: 700;
		line-height: 1.3;
	}

	p,
	figure,
	form {
		margin: 0;
	}

	.muted {
		color: var(--ba-muted);
	}

	.hint,
	.note {
		font-size: 0.875rem;
	}

	.slots {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 1rem;
	}

	fieldset {
		margin: 0;
		padding: 0;
		border: 0;
		min-width: 0;
	}

	.slot {
		display: grid;
		gap: 0.5rem;
		align-content: start;
	}

	legend {
		padding: 0;
		margin-block-end: 0.5rem;
		font-size: 0.8125rem;
		font-weight: 600;
		color: var(--ba-muted);
	}

	.thumb {
		aspect-ratio: 3 / 4;
		display: grid;
		place-items: center;
		overflow: hidden;
		border-radius: var(--radius-lg);
		background: #0b0b0d;
		font-size: 0.8125rem;
		text-align: center;
	}
	.thumb.empty {
		background: var(--surface);
		box-shadow: none;
	}
	.thumb p {
		padding: 0.5rem;
	}
	img {
		display: block;
		inline-size: 100%;
		block-size: 100%;
		object-fit: cover;
	}
	.pick {
		display: grid;
		justify-items: center;
		align-content: center;
		gap: var(--space-2);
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
		width: 2.75rem;
		height: 2.75rem;
		border-radius: 50%;
		background: var(--surface-2);
		color: var(--ink-2);
	}
	.slot:has(.file-input:focus-visible) :is(.pick, label.pc-btn) {
		outline: 2.5px solid var(--done);
		outline-offset: -2px;
	}
	.file-input {
		position: absolute;
		width: 1px;
		height: 1px;
		opacity: 0;
	}
	.slot .pc-btn {
		justify-self: start;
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
	.row-field :is(input, select) {
		flex: 1;
		width: 0;
		min-width: 0;
		border: 0;
		background: transparent;
		color: var(--ink);
		font: inherit;
		text-align: end;
	}
	.row-field :is(input, select):focus-visible {
		outline: none;
	}
	.row-field:has(:is(input, select):focus-visible) {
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
	.gap {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.25rem 0.75rem;
		padding-block: 0.5rem;
	}

	.compare {
		display: grid;
		gap: 0.75rem;
	}

	.mode {
		display: flex;
		gap: 1.25rem;
		font-size: 0.875rem;
	}

	.mode label {
		display: inline-flex;
		align-items: center;
		gap: 0.375rem;
		cursor: pointer;
	}

	input[type='radio'],
	input[type='range'] {
		accent-color: var(--ba-accent);
	}

	.stack {
		position: relative;
		aspect-ratio: 3 / 4;
		max-inline-size: 32rem;
		inline-size: 100%;
		overflow: hidden;
		border-radius: 0.25rem;
		background: color-mix(in srgb, var(--ba-ink) 6%, transparent);
	}

	.stack img {
		position: absolute;
		inset: 0;
	}

	.stack .top {
		clip-path: inset(0 0 0 var(--split));
	}

	.divider {
		position: absolute;
		inset-block: 0;
		inset-inline-start: var(--split);
		inline-size: 2px;
		margin-inline-start: -1px;
		background: #fff;
		box-shadow: 0 0 0 1px color-mix(in srgb, var(--ba-ink) 40%, transparent);
	}

	.tag {
		position: absolute;
		inset-block-start: 0.5rem;
		padding: 0.125rem 0.375rem;
		font-size: 0.75rem;
		font-weight: 600;
		background: color-mix(in srgb, #fff 85%, transparent);
		color: var(--ba-ink);
		border-radius: 0.25rem;
	}

	.tag.start {
		inset-inline-start: 0.5rem;
	}

	.tag.end {
		inset-inline-end: 0.5rem;
	}

	.range {
		max-inline-size: 32rem;
	}

	.side {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 0.75rem;
		max-inline-size: 48rem;
	}

	.side img {
		aspect-ratio: 3 / 4;
		border-radius: 0.25rem;
	}

	figcaption {
		margin-block-start: 0.25rem;
		font-size: 0.875rem;
	}

	button:focus-visible,
	input:focus-visible {
		outline: 2px solid var(--ba-accent);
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

	@media (max-width: 24rem) {
		.slots {
			gap: 0.625rem;
		}
	}
</style>
