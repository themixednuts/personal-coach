<script lang="ts">
	import { enhance, type SubmitFunction } from '$app/forms';
	import { goto } from '$app/navigation';
	import { tick, untrack } from 'svelte';
	import { Plus, X } from '@lucide/svelte';
	import { rescaled, type Draft } from '#lib/supplements/draft.js';
	import { sayTaken, type TakenNow } from '#lib/supplements/take.js';
	import { once } from '#lib/ui/action.js';
	import BarcodeScanner from '#lib/ui/BarcodeScanner.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * A shake (what goes in it, with label values) or a supplement (a name and an amount). A barcode,
	 * one more part and taking one out are answered by the server, with or without JavaScript.
	 */
	let { data, form }: PageProps = $props();
	type Answer = { draft?: Draft; note?: string; message?: string };
	const first = untrack(() => (form ?? {}) as Answer);
	let draft = $state<Draft>(untrack(() => first.draft ?? data.draft));
	let note = $state(first.note ?? '');
	let message = $state(first.message ?? '');
	const shake = $derived(data.kind === 'shake');
	const numbers = $derived(!data.numbersOff);
	const often = [
		['daily', 'Every day'],
		['trainingDays', 'Training days'],
		['whenever', 'Now and then']
	] as const;
	const values = [
		['calories', 'Energy', 'kcal'],
		['proteinG', 'Protein', 'g'],
		['carbsG', 'Carbs', 'g'],
		['fatG', 'Fat', 'g']
	] as const;

	let page = $state<HTMLElement>();
	let code = $state('');
	let codeInput = $state<HTMLInputElement>();
	let lookUp = $state<HTMLButtonElement>();
	async function scanned(found: string) {
		code = found;
		await tick();
		lookUp?.click();
	}

	const send: SubmitFunction = once(({ submitter }) => {
		const change = submitter?.getAttribute('name') === 'redraw' ? submitter.getAttribute('value') : null;
		return async ({ result, update }) => {
			const answer = ('data' in result ? (result.data ?? {}) : {}) as Answer & { saved?: string; taken?: TakenNow | null };
			if (answer.saved) {
				await goto('/food/supplements', { refreshAll: true });
				return answer.taken ? sayTaken(answer.taken) : showToast(`Saved ${answer.saved}.`);
			}
			if (result.type === 'error' || !answer.draft) {
				message = "Couldn't reach your coach. What you typed is still here.";
				return result.type === 'redirect' ? update() : undefined;
			}
			const before = draft.parts.length;
			draft = answer.draft;
			note = answer.note ?? '';
			message = answer.message ?? '';
			await tick();
			if (change === 'more') page?.querySelector<HTMLElement>(`#part-${before}-name`)?.focus();
			else if (change?.startsWith('drop')) page?.querySelector<HTMLElement>('#more')?.focus();
			if (change === 'lookup') code = '';
		};
	});
	/** Values that came with a barcode go by the amount. */
	const follow = (i: number) => (draft.parts[i] = rescaled(draft.parts[i]));
	const title = $derived(data.item?.name ?? (shake ? 'Add a shake' : 'Add a supplement'));
</script>

<svelte:head><title>{title} · Food</title></svelte:head>

{#snippet tub(i: number)}
	{#if data.tubs.length || draft.parts[i].tub}
		<label class="pc-field">
			<span>From the kitchen</span>
			<select name="part.tub" bind:value={draft.parts[i].tub}>
				<option value="">Not counted</option>
				{#each data.tubs as batch (batch.id)}<option value={batch.id}>{batch.name}</option>{/each}
				{#if draft.parts[i].tub && !data.tubs.some((batch) => batch.id === draft.parts[i].tub)}<option value={draft.parts[i].tub}>The one before</option>{/if}
			</select>
		</label>
	{:else}<input type="hidden" name="part.tub" value="" />{/if}
{/snippet}

{#snippet amount(i: number, required = false)}
	<div class="amount">
		<label class="pc-field">
			<span>Amount</span>
			<input class="pc-num" name="part.amount" inputmode="decimal" autocomplete="off" placeholder={shake ? '30' : '5'} {required} bind:value={draft.parts[i].amount} onchange={() => follow(i)} />
		</label>
		<label class="pc-field unit">
			<span class="pc-sr">Unit</span>
			<input name="part.unit" autocomplete="off" autocapitalize="none" maxlength={20} placeholder="g" list="units" bind:value={draft.parts[i].unit} />
		</label>
	</div>
{/snippet}

{#snippet hidden(i: number)}
	<input type="hidden" name="part.per" value={draft.parts[i].per} />
	<input type="hidden" name="part.source" value={draft.parts[i].source} />
	<input type="hidden" name="part.productId" value={draft.parts[i].productId} />
{/snippet}

<div class="page narrow" bind:this={page}>
	<PageHeader {title} back={{ href: '/food/supplements', label: 'Shakes & supplements' }} />

	<form method="POST" action="?/save" use:enhance={send}>
		<!-- Enter presses a form's first button. -->
		<button class="pc-sr" tabindex="-1" aria-hidden="true">Save</button>
		<input type="hidden" name="requestId" value={data.requestId} />
		{#if data.item}<input type="hidden" name="version" value={data.item.version} />{/if}
		<datalist id="units">{#each shake ? ['g', 'scoop', 'ml', 'cup', 'each'] : ['g', 'mg', 'capsule', 'tablet', 'scoop'] as unit (unit)}<option value={unit}></option>{/each}</datalist>

		{#if shake}
			<section aria-labelledby="in-h">
				<h2 class="pc-sh" id="in-h">What goes in it</h2>
				<div class="scan">
					<BarcodeScanner ondetect={scanned} />
					<label class="pc-field">
						<span>Barcode</span>
						<input bind:this={codeInput} name="barcode" inputmode="numeric" autocomplete="off" placeholder="On the tub" bind:value={code} onkeydown={(event) => { if (event.key === 'Enter') { event.preventDefault(); lookUp?.click(); } }} />
						<button class="pc-btn pc-btn--sm" bind:this={lookUp} name="redraw" value="lookup" formnovalidate>Look up</button>
					</label>
					<p class="pc-section-note" role="status">{note || 'Or type it from the label. Leave what you don’t know blank.'}</p>
				</div>
				{#each draft.parts as part, i (i)}
					<fieldset class="part">
						<legend class="pc-sr">{part.name || `Part ${i + 1}`}</legend>
						<div class="pc-fields">
							<label class="pc-field">
								<span>What</span>
								<input id="part-{i}-name" name="part.name" maxlength={80} autocomplete="off" placeholder={i ? 'Milk, banana' : 'Protein powder'} bind:value={draft.parts[i].name} />
							</label>
							{@render amount(i)}
							{#each values as [field, label, unit] (field)}
								<label class="pc-field" hidden={!numbers}>
									<span>{label}</span>
									<input class="pc-num" name="part.{field}" inputmode="decimal" autocomplete="off" placeholder="—" bind:value={draft.parts[i][field]} />
									<span class="pc-field__affix">{unit}</span>
								</label>
							{/each}
							{@render tub(i)}
						</div>
						{@render hidden(i)}
						{#if draft.parts.length > 1}
							<button class="pc-btn pc-btn--sm pc-btn--plain" name="redraw" value="drop:{i}" formnovalidate><X size={16} aria-hidden="true" />Take out {part.name || 'this'}</button>
						{/if}
					</fieldset>
				{/each}
				{#if numbers}<p class="pc-section-note">Energy, protein, carbs and fat are for that amount.</p>{/if}
				{#if draft.parts.length < 12}
					<button class="pc-btn" id="more" name="redraw" value="more" formnovalidate><Plus size={18} aria-hidden="true" />Add something else</button>
				{/if}
			</section>
			<label class="pc-field name">
				<span>Name</span>
				<input name="name" maxlength={80} autocomplete="off" placeholder={draft.parts[0]?.name || 'Shake'} bind:value={draft.name} />
			</label>
		{:else}
			<div class="pc-fields">
				<label class="pc-field">
					<span>Name</span>
					<input name="name" maxlength={80} required autocomplete="off" placeholder="As on the label" bind:value={draft.name} />
				</label>
				{@render amount(0)}
				{@render tub(0)}
			</div>
			{@render hidden(0)}
			<p class="pc-section-note">How much you take is up to you. Leave it blank if you don't know.</p>
		{/if}

		<fieldset class="pc-labelled often">
			<legend>How often</legend>
			<div class="pc-chips">
				{#each often as [value, label] (value)}
					<label class="pc-chip"><input type="radio" name="often" {value} bind:group={draft.often} />{label}</label>
				{/each}
			</div>
		</fieldset>
		<p class="pc-section-note">
			{draft.often === 'whenever' ? 'Today says nothing about it. It is one tap in Food.' : 'Today has one line for it until you log it. A day without is fine.'}
		</p>

		{#if message}<p class="pc-error" role="alert">{message}</p>{/if}
		<div class="save">
			{#if !data.item}<button class="pc-btn pc-btn--lg pc-btn--primary" name="take" value="1">Save and log one now</button>{/if}
			<button class={['pc-btn pc-btn--lg', data.item && 'pc-btn--primary']}>Save</button>
		</div>
	</form>
	{#if data.item}
		<form class="remove" method="POST" action="?/remove" use:enhance={once()}>
			<button class="pc-btn pc-btn--lg pc-btn--plain">Remove {data.item.name}</button>
		</form>
	{/if}
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.scan {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		margin-bottom: var(--space-3);
	}
	fieldset {
		min-width: 0;
		margin: 0 0 var(--space-3);
		padding: 0;
		border: 0;
	}
	/* A long name in the kitchen list doesn't push the values out of the card. */
	.pc-fields {
		grid-template-columns: minmax(0, 1fr);
	}
	.amount,
	.amount + .pc-field {
		box-shadow:
			inset var(--space-4) 0 0 0 var(--surface),
			inset 0 1px 0 var(--hairline);
	}
	.amount {
		display: flex;
	}
	#more {
		margin-top: var(--space-3);
	}
	.amount .pc-field {
		flex: 1;
		min-width: 0;
		border-radius: 0;
		background: none;
		box-shadow: none;
	}
	.amount .pc-field:focus-within {
		box-shadow: inset 0 0 0 2px var(--ink);
	}
	.amount .pc-field:first-child {
		padding-right: var(--space-2);
	}
	/* The unit stands right after the number, at the same edge as the other values. */
	.amount .unit {
		flex: 0 1 auto;
		padding-left: 0;
	}
	.amount .unit input {
		field-sizing: content;
		flex: none;
		width: auto;
		min-width: 1.75rem;
		max-width: 8rem;
		text-align: end;
	}
	/* No room for an arrow: the suggestions open by typing or a tap. */
	.amount .unit input::-webkit-calendar-picker-indicator {
		display: none !important;
	}
	.pc-field[hidden] {
		display: none;
	}
	.pc-field select {
		max-width: 60%;
	}
	.part .pc-btn {
		min-height: var(--tap);
	}
	.name {
		margin: var(--space-4) 0;
	}
	.often {
		margin: var(--space-4) 0 0;
	}
	.save {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-5);
	}
	.remove {
		margin-top: var(--space-2);
	}
	.remove .pc-btn {
		color: var(--danger);
	}
</style>
