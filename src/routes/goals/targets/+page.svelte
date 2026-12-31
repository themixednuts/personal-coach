<script lang="ts">
	import { energyBasis, heldText, nextSteps, notMedical, proteinBasis, rangeText } from '#lib/intake.js';
	import { waterText } from '#lib/supplements/known.js';
	import AskCard from '#lib/ui/AskCard.svelte';
	import FieldRow from '#lib/ui/FieldRow.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	/** What the owner's own data says about eating, then the targets they set themselves, which win. */
	const goal = $derived(data.profile.goal);
	const intake = $derived(data.intake);
	const on = $derived(!goal.foodNumbersOff);
	const steps = $derived(nextSteps(intake?.missing.filter((step) => step.need !== 'aboutYou' || !data.askAbout) ?? []));
	const value = (name: 'calories' | 'proteinG' | 'fatG') => {
		const typed = form?.input?.[name];
		if (typed !== undefined) return typed;
		const saved = goal[name];
		return saved === null ? '' : String(saved);
	};
</script>

<svelte:head><title>Targets · Goals</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Targets" back={{ href: '/goals', label: 'Goals' }} />
	{#if on && intake}
		<section class="worked" aria-labelledby="worked-h">
			<h2 class="pc-sh" id="worked-h">From your own data</h2>
			{#if intake.held}<p class="pc-callout held" role="note">{heldText[intake.held]}</p>{/if}
			{#if intake.held !== 'under18'}
				<dl class="pc-card is-flush pc-list">
					<div class="pc-row is-fact">
						<dt class="pc-row__meta">Protein a day</dt>
						<dd>
							{#if intake.protein}<span class="pc-num">{rangeText(intake.protein, 'g')}</span>
								<span class="pc-row__meta">{proteinBasis(intake.protein)}</span>
							{:else}<span class="pc-unknown">Unknown</span>{/if}
						</dd>
					</div>
					<div class="pc-row is-fact">
						<dt class="pc-row__meta">Calories a day</dt>
						<dd>
							{#if intake.aim}<span class="pc-num">{rangeText(intake.aim, 'kcal')}</span>
								<span class="pc-row__meta">{energyBasis(intake)}</span>
							{:else}<span class="pc-unknown">Unknown</span>
								<span class="pc-row__meta">A formula alone would be a guess.</span>{/if}
						</dd>
					</div>
				</dl>
				{#if intake.water}<p class="pc-callout held" role="note">{waterText(intake.water)}</p>{/if}
				{#if intake.tooFast}<p class="pc-callout held" role="note">Your weight is going down faster than 1% a week. Eating a bit more protects your muscle.</p>{/if}
				{#if steps.length}
					<h3 class="pc-caption better">What would make this better</h3>
					<ol class="pc-card is-flush pc-list">
						{#each steps as step (step.text)}
							<li class="pc-row"><span class="pc-row__body">{step.text}</span>{#if step.link}<a class="pc-btn pc-btn--sm" href={step.link.href}>{step.link.label}</a>{/if}</li>
						{/each}
					</ol>
				{/if}
			{/if}
			<p class="pc-section-note">Calories a watch says you burned aren't added: they can be off by a fifth or more. {notMedical}</p>
		</section>
		{#if data.askAbout && intake.missing.some((step) => step.need === 'aboutYou')}
			<AskCard
				title="Your height, age and sex?"
				body="They give a first range of calories, until your own log is enough. Used for nothing else."
				answer={{ label: 'Add them', href: '/goals/about' }}
				dismiss={{ label: "Don't ask", action: '/goals/about?/never' }}
			/>
		{/if}
	{/if}
	<SettingsForm failure="Couldn't save goals. Try again." version={data.profile.version} message={form?.message}>
		{#if on}
		<div class="own">
		<h2 class="pc-sh">Your own targets</h2>
		<div class="pc-card is-flush pc-list">
			<FieldRow name="calories" label="Calories" unit="kcal" grouped value={value('calories')} />
			<FieldRow name="proteinG" label="Protein" unit="g" grouped value={value('proteinG')} />
			<FieldRow name="fatG" label="Fat" unit="g" grouped value={value('fatG')} />
			<div class="carbs">
				<span class="label">Carbs</span>
				<span class="value">
					<output class="pc-num" class:none={data.profile.carbsG === null}>{data.profile.carbsG?.toLocaleString('en-US') ?? '—'}</output>
					<span class="unit" aria-hidden="true">g</span>
				</span>
			</div>
		</div>
		<p class="pc-section-note">Optional. What you enter always wins. Carbs calculate from the rest.</p>
		</div>
		{/if}
		<div class="pc-card is-flush">
			<label class="switch-row">
				Show calories and protein
				<input class="pc-switch" type="checkbox" role="switch" name="numbers" defaultChecked={on} />
			</label>
		</div>
		<p class="helper">Off, Food shows no numbers for eating and works none out. Dishes and groceries stay.</p>
	</SettingsForm>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.worked {
		margin-bottom: var(--space-4);
	}
	.pc-sh:first-child {
		margin-top: 0;
	}
	dd .pc-row__meta {
		max-width: 60ch;
		font-size: 13px;
		line-height: 18px;
	}
	.held {
		margin: var(--space-3) 0;
	}
	.better {
		margin: var(--space-4) var(--space-1) var(--space-2);
	}
	.carbs {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-4);
		min-height: 3.25rem;
		padding: 0 var(--space-4);
	}
	.label {
		color: var(--ink-2);
		font-size: 14px;
		font-weight: var(--weight-medium);
	}
	.value {
		display: flex;
		align-items: baseline;
		gap: var(--space-1);
	}
	output {
		font-weight: var(--weight-bold);
	}
	output.none {
		color: var(--ink-3);
		font-weight: var(--weight-regular);
	}
	.unit {
		min-width: 2rem;
		color: var(--ink-3);
		font-size: var(--fs-footnote);
	}
</style>
