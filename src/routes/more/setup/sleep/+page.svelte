<script lang="ts">
	import { enhance } from '$app/forms';
	import { learnedText, nightsText } from '#lib/sleep.js';
	import { once } from '#lib/ui/action.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	/** When the owner usually sleeps: from Apple Health, in their own words, or not used at all. */
	let { data, form }: PageProps = $props();
	const sleep = $derived(data.sleep);
	const learned = $derived(sleep.learned);
	const off = $derived(sleep.source === 'off');
	const value = (key: 'asleep' | 'awake') => {
		const known = learned?.[key];
		return form?.input?.[key] ?? sleep[key] ?? (known && known.steady !== 'varies' ? known.middle : '');
	};
	const action = (name: string) => `?/${name}${data.back.href === '/more/setup' ? '' : `&from=${data.back.href}`}`;
</script>

<svelte:head><title>Usual sleep · Settings</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Usual sleep" back={data.back} />

	<p class="why">Your days still start at midnight. This only tells which evening you're in when you eat or train after it.</p>

	{#if off}
		<div class="pc-card">
			<p>Not used. What you do after midnight counts only for the new day.</p>
			<form method="POST" action={action('learn')} use:enhance={once()}><button class="pc-btn">Use it again</button></form>
		</div>
	{:else if learned || sleep.nights}
		<section class="pc-card" aria-labelledby="learned-h">
			<h2 class="pc-headline" id="learned-h">From Apple Health</h2>
			{#if learned}
				<p class="pc-num">{learnedText(learned)}</p>
				<p class="pc-section-note">Your last {nightsText(learned.nights)}{sleep.source === 'owner' ? '. Your own times are used instead' : ''}.</p>
			{:else}
				<p>{nightsText(sleep.nights)} so far, too few to tell what is usual.</p>
			{/if}
			{#if sleep.source === 'owner'}
				<form method="POST" action={action('learn')} use:enhance={once()}><button class="pc-btn">Use Apple Health</button></form>
			{/if}
		</section>
	{/if}

	{#if form?.message}<p class="pc-error" role="alert">{form.message}</p>{/if}
	<form class="own" method="POST" action={action('save')} use:enhance={once()}>
		<fieldset>
			<legend class="pc-headline">Your own times</legend>
			<div class="pc-fields">
				<label class="pc-field"><span>Asleep</span><input type="time" name="asleep" required defaultValue={value('asleep')} /></label>
				<label class="pc-field"><span>Up</span><input type="time" name="awake" required defaultValue={value('awake')} /></label>
			</div>
		</fieldset>
		<button class="pc-btn pc-btn--lg pc-btn--primary">Save</button>
	</form>
	{#if !off}
		<form class="off" method="POST" action={action('off')} use:enhance={once()}><button class="pc-btn pc-btn--plain">Don't use my sleep</button></form>
	{/if}
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.why {
		margin-bottom: var(--space-4);
		color: var(--ink-2);
	}
	.pc-card {
		display: grid;
		gap: var(--space-2);
	}
	.pc-card .pc-section-note {
		padding: 0;
	}
	.pc-card form {
		margin-top: var(--space-2);
	}
	.own {
		display: grid;
		gap: var(--space-4);
		margin-top: var(--space-5);
	}
	fieldset {
		margin: 0;
		padding: 0;
		border: 0;
	}
	legend {
		padding: 0 0 var(--space-3);
	}
	.off {
		margin-top: var(--space-3);
	}
	.off button {
		width: 100%;
	}
</style>
