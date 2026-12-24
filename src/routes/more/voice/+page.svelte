<script lang="ts">
	/**
	 * Settings › Voice: Hex's state in its own words, the model and language the mic uses, and the
	 * model download as an explicit owner press with progress. Nothing here downloads on its own;
	 * changing the model or language never changes Hex's settings.
	 */
	import { enhance } from '$app/forms';
	import { Download } from '@lucide/svelte';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const status = $derived(data.status);
	const voice = $derived(data.voice);
	const models = $derived(data.models.kind === 'models' ? data.models.models.models : []);
	const selected = $derived(models.find((m) => m.id === voice?.model) ?? models.find((m) => m.selected) ?? null);
	const languages = $derived(
		selected ? [...(selected.supportsLanguageDetection ? ['auto'] : []), ...selected.languages] : voice ? [voice.language] : []
	);

	const stateLabel: Record<string, string> = {
		ready: 'Ready',
		disabled: 'Off',
		notInstalled: 'Hex not installed',
		hexNotRunning: 'Hex not running',
		unsupported: 'Hex too old',
		modelUnknown: 'Model unknown',
		modelNotPrepared: 'Model not downloaded',
		unavailable: 'Unavailable'
	};
	const backendLabel: Record<string, string> = { hexEmbedded: 'Hex (built in)', hexApp: 'Hex app' };
	// Rounded up, as the server words it ("about 732 MB").
	const mb = (bytes: number) => `${Math.ceil(bytes / 1_000_000)} MB`;
	const languageName = (code: string) => {
		if (code === 'auto') return 'Detect automatically';
		try {
			return new Intl.DisplayNames(['en'], { type: 'language' }).of(code) ?? code;
		} catch {
			return code;
		}
	};

	/** The download needs the model to be missing; its size is Hex's catalog figure. */
	const downloadBytes = $derived(selected?.downloadBytes ?? status?.modelDownloadBytes ?? null);
	const needsDownload = $derived(
		!!status && (status.state === 'modelNotPrepared' || (!!selected && !selected.installed && status.modelReady === false))
	);
	const downloadLabel = $derived(`Download speech model${downloadBytes ? ` (~${mb(downloadBytes)})` : ''}`);

	let progress = $state<{ phase: string; done?: number; total?: number } | null>(null);
	let problem = $state<string | null>(null);
	const errorText = (code: string) =>
		code === 'ok'
			? null
			: code === 'interrupted'
				? 'The download stopped before it finished. Try again.'
				: `The download didn't finish (${code}). Try again.`;

	/** With JavaScript: read Hex's progress events as they come. */
	async function download(event: SubmitEvent) {
		event.preventDefault();
		const formEl = event.currentTarget as HTMLFormElement;
		problem = null;
		progress = { phase: 'starting' };
		const response = await fetch(formEl.action, {
			method: 'POST',
			body: new FormData(formEl),
			headers: { accept: 'text/event-stream' }
		}).catch(() => null);
		if (!response?.ok || !response.body) {
			progress = null;
			problem = (await response?.text().catch(() => null)) || "Couldn't start the download. Try again.";
			return;
		}
		const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
		let buffer = '';
		let outcome = 'interrupted';
		for (;;) {
			const { value, done } = await reader.read();
			if (done) break;
			buffer += value;
			const blocks = buffer.split(/\r?\n\r?\n/);
			buffer = blocks.pop() ?? '';
			for (const block of blocks) {
				const name = /^event:\s*(\w+)/m.exec(block)?.[1];
				let body: Record<string, unknown> = {};
				try {
					body = JSON.parse(/^data:\s*(.*)$/m.exec(block)?.[1] ?? '{}');
				} catch {
					body = {};
				}
				if (name === 'progress') {
					const phase = String(body.type ?? 'working');
					progress = {
						phase,
						...(typeof body.downloadedBytes === 'number' ? { done: body.downloadedBytes } : {}),
						...(typeof body.totalBytes === 'number' ? { total: body.totalBytes } : {})
					};
				} else if (name === 'ok') outcome = 'ok';
				else if (name === 'error') outcome = typeof body.code === 'string' ? body.code : 'error';
			}
		}
		progress = null;
		problem = errorText(outcome);
		if (outcome === 'ok') showToast('Speech model ready.');
		await refreshQuietly('all');
	}

	const phaseText = (p: NonNullable<typeof progress>) =>
		p.phase === 'downloading'
			? p.total
				? `Downloading ${mb(p.done ?? 0)} of ${mb(p.total)}`
				: 'Downloading'
			: p.phase === 'verifying'
				? 'Checking the download'
				: p.phase === 'loading'
					? 'Loading the model'
					: 'Starting';
	const preparedProblem = $derived(data.prepared && data.prepared !== 'ok' ? errorText(data.prepared.code) : null);
</script>

<svelte:head><title>Voice · Settings</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Voice" back={{ href: '/more', label: 'Settings' }} />

	{#if !status}
		<section class="pc-empty" aria-labelledby="unreach-h">
			<h2 class="pc-empty__title" id="unreach-h">Can't reach your coach server</h2>
			<p class="pc-empty__body">Voice settings show once it answers.</p>
		</section>
	{:else}
		<section aria-labelledby="state-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="state-h">Status</h2></div>
			<dl class="pc-card is-flush facts">
				<div><dt>Voice</dt><dd data-state={status.state}>{stateLabel[status.state] ?? status.state}</dd></div>
				<!-- Off is this screen's own switch: its reason only points here. -->
				{#if status.reason && status.state !== 'disabled'}<div class="reason"><dd>{status.reason}</dd></div>{/if}
				<div><dt>Engine</dt><dd>{status.backend ? (backendLabel[status.backend] ?? status.backend) : 'Not found'}{status.hexVersion ? ` · ${status.hexVersion}` : ''}</dd></div>
				<div><dt>Model</dt><dd>{selected?.name ?? status.model}{status.modelReady ? ' · downloaded' : ''}</dd></div>
				<div><dt>Language</dt><dd>{languageName(status.language)}</dd></div>
			</dl>
		</section>

		{#if needsDownload}
			<section id="download" aria-labelledby="download-h">
				<div class="pc-sh"><h2 class="pc-sh__title" id="download-h">Speech model</h2></div>
				<form class="pc-card stack" method="POST" action="/more/voice/prepare" onsubmit={download}>
					<input type="hidden" name="model" value={selected?.id ?? status.model} />
					<input type="hidden" name="language" value={status.language} />
					<p class="pc-body">
						Voice needs {selected?.name ?? 'the speech model'} on your PC{downloadBytes ? ` (about ${mb(downloadBytes)})` : ''}. It downloads only when you press the button.
					</p>
					{#if progress}
						<div class="progress" role="status" aria-live="polite">
							<span>{phaseText(progress)}</span>
							{#if progress.total}
								<progress max={progress.total} value={progress.done ?? 0}></progress>
							{:else}
								<progress></progress>
							{/if}
						</div>
					{/if}
					{#if problem ?? preparedProblem}<p class="error" role="alert">{problem ?? preparedProblem}</p>{/if}
					<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={!!progress}><Download size={18} aria-hidden="true" />{downloadLabel}</button>
				</form>
			</section>
		{/if}

		{#if voice}
			<section aria-labelledby="prefs-h">
				<div class="pc-sh"><h2 class="pc-sh__title" id="prefs-h">Mic</h2></div>
				<form class="pc-card stack" method="POST" action="?/save" use:enhance={() => async ({ result, update }) => {
					await update({ reset: false });
					if (result.type === 'success' || result.type === 'redirect') showToast('Voice settings saved.');
				}}>
					<input type="hidden" name="version" value={voice.version} />
					<fieldset class="pc-seg" aria-label="Voice">
						<label><input type="radio" name="enabled" value="true" defaultChecked={voice.enabled} /> On</label>
						<label><input type="radio" name="enabled" value="false" defaultChecked={!voice.enabled} /> Off</label>
					</fieldset>
					{#if models.length}
						<label class="pc-field">
							<span>Model</span>
							<select name="model">
								{#each models as model (model.id)}
									<option value={model.id} selected={model.id === voice.model}>{model.name}{model.installed ? '' : model.downloadBytes ? ` (not downloaded, ${mb(model.downloadBytes)})` : ' (not downloaded)'}</option>
								{/each}
							</select>
						</label>
					{:else if data.models.kind === 'unavailable'}
						<p class="pc-row__meta">Models: {data.models.message}</p>
					{/if}
					{#if languages.length}
						<label class="pc-field">
							<span>Language</span>
							<select name="language">
								{#each languages as code (code)}
									<option value={code} selected={code === voice.language}>{languageName(code)}</option>
								{/each}
							</select>
						</label>
					{/if}
					{#if form?.message}<p class="error" role="alert">{form.message}</p>{/if}
					<button class="pc-btn pc-btn--lg">Save</button>
					<p class="pc-row__meta">Changing these doesn't change Hex's own settings and never downloads anything.</p>
				</form>
			</section>
		{/if}
	{/if}
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	section + section {
		margin-top: var(--space-4);
	}
	.facts div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
	}
	.facts dt {
		color: var(--ink-2);
	}
	.facts dd {
		margin: 0;
		font-weight: 600;
		text-align: end;
		overflow-wrap: anywhere;
	}
	.facts .reason dd {
		font-weight: 450;
		text-align: start;
		color: var(--ink-2);
	}
	.stack {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.stack select {
		width: 100%;
		min-width: 0;
	}
	.pc-seg {
		display: flex;
		border: 0;
		margin: 0;
		padding: 0;
	}
	.pc-seg > label {
		flex: 1;
	}
	.progress {
		display: grid;
		gap: var(--space-1);
		font-weight: 600;
	}
	.progress progress {
		width: 100%;
	}
	.error {
		color: var(--danger);
		font-weight: 600;
	}
</style>
