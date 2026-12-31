<script lang="ts">
	import { untrack } from 'svelte';
	import { enhance } from '$app/forms';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { Trash2 } from '@lucide/svelte';
	import { once } from '#lib/ui/action.js';
	import { weightsText } from '#lib/fitness/gear.js';
	import GearCorrection from '#lib/fitness/GearCorrection.svelte';
	import GearPicker from '#lib/fitness/GearPicker.svelte';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const place = $derived(data.place);
	const errors = $derived((form?.errors ?? {}) as Record<string, string>);
	const placeError = $derived(
		Object.entries(errors).find(([field]) => field.startsWith(`locations[${data.index}]`))?.[1]
	);

	// Every change saves by itself, so what was there before is what this page opened with.
	const opened = untrack(() => weightsText(data.place.sizes));
	$effect(() => {
		if (page.url.searchParams.has('was') || weightsText(place.sizes) === opened) return;
		const to = new URL(page.url.href);
		to.searchParams.set('was', opened);
		void goto(to, { replace: true, reset: false });
	});
</script>

<svelte:head><title>{place.name} · Places & equipment</title></svelte:head>

<div class="page narrow">
	<PageHeader
		title={place.name}
		back={data.back === '/train' ? { href: '/train', label: 'Train' } : { href: '/train/plan/places', label: 'Places' }}
	/>

	<SettingsForm
		failure="Couldn't save your plan. Try again."
		version={data.plan.version}
		message={form?.message}
		action={data.back === '/train' ? '?/save&from=fitness' : '?/save'}
	>
		<div class="pc-card is-flush group">
			<label class="name-row">
				<span>Name</span>
				<input class="name" name="name" defaultValue={place.name} maxlength="40" required autocomplete="off" />
			</label>
			<label class="switch-row">
				<span>Default place</span>
				<!-- The default can only move to another place, so it stays on here once set. -->
				<input
					class="pc-switch"
					type="checkbox"
					role="switch"
					name="default"
					defaultChecked={place.isDefault}
					disabled={place.isDefault}
				/>
			</label>
		</div>

		<GearPicker {place} unit={data.plan.units} />
		<p class="helper">Bodyweight exercises need nothing checked.</p>
		{#if placeError}<p class="pc-error" role="alert">{placeError}</p>{/if}
	</SettingsForm>
	<GearCorrection offer={data.offer} leave={{ href: data.leave, label: 'Leave them' }} answer={form} />

	<form
		class="remove"
		method="POST"
		action="?/remove"
		use:enhance={once(() =>
			async ({ result, update }) => {
				if (result.type === 'failure') showToast(String(result.data?.message ?? "Couldn't remove the place. Try again."));
				await update();
			})}
	>
		<button class="pc-btn pc-btn--plain danger"><Trash2 size={18} aria-hidden="true" /> Remove place</button>
	</form>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.name-row {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 3.25rem;
		padding: 0 var(--space-4);
		font-weight: var(--weight-medium);
	}
	.name {
		flex: 1;
		min-width: 0;
		min-height: var(--tap);
		border: 0;
		background: transparent;
		color: var(--ink-2);
		font-size: var(--fs-body);
		text-align: end;
	}
	.name:focus-visible {
		outline: 2.5px solid var(--done);
		border-radius: 8px;
	}
	.remove {
		display: grid;
		margin-top: var(--space-8);
	}
	.danger {
		color: var(--danger);
	}
</style>
