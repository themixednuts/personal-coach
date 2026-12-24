<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import CueToggle from '#lib/cues/CueToggle.svelte';
	import { say } from '#lib/cues/speaker.svelte.js';
	import { cookStepCue } from '#lib/cues/templates.js';
	import { enhance, type SubmitFunction } from '$app/forms';
	import { goto } from '$app/navigation';
	import { ArrowLeft, ArrowRight, Check, ChevronRight, CircleCheck, CookingPot, Play, ShoppingBasket, Timer, X } from '@lucide/svelte';
	import { prefersReducedMotion } from 'svelte/motion';
	import { fly } from 'svelte/transition';
	import { nutritionGap } from '#lib/recipes.js';
	import { lessonHref, lessons, type LessonId } from './lessons/index.js';
	import LessonSheet from './lessons/LessonSheet.svelte';
	import LessonThumb from './lessons/LessonThumb.svelte';
	import TimerRow from './TimerRow.svelte';
	import { CookTimers, stated } from './timers.svelte.js';
	import { CookProgress } from './progress.svelte.js';
	import Receipt from './Receipt.svelte';
	import type { Cook, CookRecipe } from '#lib/server/cooking.js';
	import type { PantryItem } from '#lib/server/pantry.js';
	import { dayTime } from '#lib/dates.js';
	import { BackSheet, here } from '#lib/sheets/back.svelte.js';
	import { capital, unitFor } from '#lib/text.js';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';

	/**
	 * Full-screen cook mode (v2): one step at a time, big type, controls in thumb reach, what is on
	 * hand line by line, and "I cooked this" (cook complete): food is logged only when the recipe
	 * states its nutrition, and the ingredients come out of the pantry. Steps change without the
	 * server, so a lost connection doesn't stop the cooking; where it is gets saved as it goes.
	 */
	let {
		recipe,
		requestId,
		done = null,
		message = null,
		already = null
	}: {
		recipe: CookRecipe;
		requestId: string;
		/** The finished cook the address names. */
		done?: { cook: Cook; leftovers: readonly PantryItem[]; ranOut: readonly { name: string; listed: boolean }[] } | null;
		message?: string | null;
		/** It was cooked just before: when, and that one's receipt. */
		already?: { at: string; href: string } | null;
	} = $props();

	const step = $derived(here.state.cookStep ?? recipe.step);
	const current = $derived(recipe.steps[step - 1] ?? null);
	const recipeHref = $derived(`/food/recipes/${encodeURIComponent(recipe.id)}`);
	const base = $derived(`${recipeHref}/cook`);
	const stepUrl = (to: number) => `${base}?step=${to}`;
	const last = $derived(step >= recipe.stepCount);
	const qty = (n: number) => new Intl.NumberFormat('en-US', { maximumFractionDigits: 2 }).format(n);

	const notCountedText = { optional: 'Optional', garnish: 'Garnish', staple: 'Staple', toTaste: 'To taste' } as const;
	const toBuy = $derived(recipe.ingredients.filter((i) => i.pantry.status === 'none' || i.pantry.status === 'short'));
	const pantryNote = (i: CookRecipe['ingredients'][number]) => {
		const p = i.pantry;
		if (p.status === 'have') return null;
		if (p.status === 'amountUnknown') return 'On hand · amount unknown';
		if (p.status === 'notCounted') return `${p.notCountedReason ? notCountedText[p.notCountedReason] : 'Not counted'} · not counted`;
		const amount = p.short !== null ? ` ${qty(p.short)}${p.shortUnit && p.shortUnit !== 'each' ? ` ${unitFor(p.short, p.shortUnit)}` : ''}` : '';
		const label = p.status === 'short' ? 'Short' : 'Missing';
		return amount ? `${label} · buy${amount}` : label;
	};

	// ---- The cook under way: the step and the timers, saved as they change ----
	/** Only a new answer counts: any refresh of the page hands over the same one again. */
	const loaded = $derived(recipe.cook);
	let cook = $derived(loaded);
	const cookId = $derived(cook?.id ?? requestId);
	const progress = new CookProgress(
		() => base,
		() => cookId,
		(saved) => {
			cook = saved;
			timers.show(saved.timers);
		}
	);
	const timers = new CookTimers(untrack(() => recipe.cook?.timers), (change) => progress.save(change));
	$effect(() => timers.tick());
	$effect(() => {
		const saved = loaded?.timers ?? [];
		untrack(() => {
			if (!progress.waiting) timers.show(saved);
		});
	});
	$effect(() => {
		// Looking at the first step isn't cooking yet.
		const at = step;
		untrack(() => {
			if (at !== (cook?.step ?? 1) && !done) progress.save({ step: at });
		});
	});
	onMount(() => {
		// Back from another app or tab: what was started or stopped there shows here.
		const onseen = () => {
			if (document.visibilityState === 'visible' && navigator.onLine && !progress.waiting) void refreshQuietly('coach:kitchen');
		};
		document.addEventListener('visibilitychange', onseen);
		return () => {
			document.removeEventListener('visibilitychange', onseen);
			progress.stop();
		};
	});
	/** A cook left open that long is likelier a new one now. */
	const old = $derived(cook && Date.now() - Date.parse(cook.startedAt) > 6 * 3_600_000 ? cook : null);

	const pantrySheet = new BackSheet('ingredients-sheet');
	const doneSheet = new BackSheet('cook-done');
	const receipt = $derived(done?.cook ?? null);
	const shownReceipt = $derived(receipt?.id);
	$effect(() => {
		if (message || shownReceipt) untrack(() => (doneSheet.open = true));
	});

	// Spoken cues (off unless the owner turned them on): the step's own text, and the timers.
	$effect(() => {
		const shown = current;
		const count = recipe.stepCount;
		if (shown) untrack(() => say('cookStep', cookStepCue(shown, count)));
	});

	// With many steps, the current one stays in view among the numbers.
	let numbers = $state<HTMLElement>();
	$effect(() => {
		const here = numbers?.children[step - 1] as HTMLElement | undefined;
		if (here && numbers) numbers.scrollTo({ left: here.offsetLeft - (numbers.clientWidth - here.clientWidth) / 2 });
	});

	/** Every step is already here, so changing it needs no answer from anywhere. */
	function go(to: number, replace = false) {
		here.enter(stepUrl(to), { cookStep: to }, replace);
		void tick().then(() => {
			focusNext();
			const card = document.getElementById('cook-step');
			if (card && card.getBoundingClientRect().top < 0) card.scrollIntoView();
		});
	}
	function onstep(event: MouseEvent, to: number) {
		if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
		event.preventDefault();
		go(to);
	}
	// Arrow keys move between steps unless the person is typing.
	function onkeydown(event: KeyboardEvent) {
		if (event.metaKey || event.ctrlKey || event.altKey) return;
		if ((event.target as HTMLElement | null)?.closest('input, textarea, select, dialog[open]')) return;
		const target = event.key === 'ArrowRight' ? (last ? 0 : step + 1) : event.key === 'ArrowLeft' ? step - 1 : 0;
		if (target < 1) return;
		event.preventDefault();
		go(target, true);
	}
	// Next stays under the keyboard from step to step; on the last one "I cooked this" takes over.
	let controls = $state<HTMLElement>();
	function focusNext() {
		if (document.activeElement && document.activeElement !== document.body) return;
		controls?.querySelector<HTMLElement>('.pc-btn--primary')?.focus({ preventScroll: true });
	}
	async function timerStopped() {
		await tick();
		focusNext();
	}

	// A lesson opens over the step, so the place, the timers and what was typed all stay.
	let lesson = $state<LessonId | null>(null);
	function openLesson(event: MouseEvent, id: LessonId) {
		if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
		event.preventDefault();
		lesson = id;
	}

	let saving = $state(false);
	let toDiary = $state<HTMLElement>();
	// What was filled in outlives a reload, until it is saved.
	const draftKey = $derived(`coach:cook:${recipe.id}`);
	let eaten = $state('1');
	let deduct = $state(true);
	onMount(() => {
		const draft = JSON.parse(sessionStorage.getItem(draftKey) ?? 'null');
		if (draft) ({ eaten, deduct } = draft);
	});
	const keepDraft = () => sessionStorage.setItem(draftKey, JSON.stringify({ eaten, deduct }));
	/** No answer: it may have been saved. The same press again is the same request. */
	let unanswered = $state(false);
	/** The receipt takes the place of the open sheet. */
	const showReceipt = (href: string) => goto(href, { invalidateAll: true, replaceState: true, state: here.state });
	function seeReceipt(event: MouseEvent, href: string) {
		if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey) return;
		event.preventDefault();
		void showReceipt(href);
	}
	const complete: SubmitFunction = ({ cancel }) => {
		if (saving) return cancel();
		saving = true;
		unanswered = false;
		return async ({ result, update }) => {
			if (result.type === 'redirect') {
				sessionStorage.removeItem(draftKey);
				await showReceipt(result.location);
				showToast('Saved. Enjoy.');
				await tick();
				toDiary?.focus();
			} else if (result.type === 'failure' && result.status < 500) await update({ reset: false });
			else unanswered = true;
			saving = false;
		};
	};
</script>

<svelte:head><title>{recipe.name} · Cook</title></svelte:head>
<svelte:window {onkeydown} />

{#snippet ingredients()}
	<ul class="pc-card is-flush pc-list">
		{#each recipe.ingredients as i (i.position)}
			{@const note = pantryNote(i)}
			<li class="pc-row ing">
				<span class="pc-radio" class:is-on={i.pantry.status === 'have' || i.pantry.status === 'amountUnknown'} aria-hidden="true">
					{#if i.pantry.status === 'have' || i.pantry.status === 'amountUnknown'}<Check size={14} strokeWidth={3} />{/if}
				</span>
				<span class="pc-row__body">
					<span class="pc-row__title">{capital(i.item ?? i.line)}</span>
					{#if note}<span class="pc-row__meta" class:hot={i.pantry.status === 'none' || i.pantry.status === 'short'}>{note}</span>{/if}
				</span>
				{#if i.item && i.quantity !== null}<span class="pc-row__trail">{i.line.replace(i.item, '').trim()}</span>{/if}
			</li>
		{/each}
	</ul>
{/snippet}

<article class="cook">
	<header class="cook-bar">
		<a class="pc-iconbtn" href={recipeHref} aria-label="Close cook mode"><X size={22} aria-hidden="true" /></a>
		<CueToggle />
		<div class="cook-title">
			<h1>{recipe.name}</h1>
			<span class="pc-row__meta">{recipe.stepCount ? `Step ${step} of ${recipe.stepCount}` : 'No steps'}</span>
		</div>
		<a
			class="pc-iconbtn basket"
			href="#ingredients-sheet"
			onclick={(e) => {
				e.preventDefault();
				pantrySheet.open = true;
			}}
			aria-label="Ingredients, {recipe.ingredients.length} items{toBuy.length ? `, ${toBuy.length} to buy` : ''}"
		>
			<ShoppingBasket size={22} aria-hidden="true" />
			{#if toBuy.length}<span class="badge" aria-hidden="true">{toBuy.length}</span>{/if}
		</a>
		{#if !lesson}<div class="running"><TimerRow {timers} onstop={timerStopped} /></div>{/if}
	</header>

	<div class="layout">
		<div>
			{#if recipe.stepCount > 1}
				<nav class="steps" aria-label="Steps" bind:this={numbers}>
					{#each recipe.steps as s (s.number)}
						<a
							href={stepUrl(s.number)}
							onclick={(event) => onstep(event, s.number)}
							aria-current={s.number === step ? 'step' : undefined}
							class:is-done={s.number < step}
							aria-label="Step {s.number}{s.number < step ? ', done' : ''}"
							>{#if s.number < step}<Check size={18} strokeWidth={3} aria-hidden="true" />{:else}<span class="pc-num">{s.number}</span>{/if}</a
						>
					{/each}
				</nav>
			{/if}

			{#if old}
				<form class="old" method="POST" action="?/startOver" use:enhance={() => ({ result }) => result.type === 'redirect' ? goto(result.location, { invalidateAll: true }) : showToast("Couldn't start over. Try again.")}>
					<span class="pc-section-note">Started {dayTime(old.startedAt)}</span>
					<button class="pc-btn pc-btn--sm" name="cook" value={old.id}>Start over</button>
				</form>
			{/if}
			<section id="cook-step" class="pc-card step" aria-labelledby="step-h">
				<div aria-live="polite">
				{#key `${recipe.id}:${step}`}
					<div in:fly={{ x: prefersReducedMotion.current ? 0 : 8, duration: prefersReducedMotion.current ? 0 : 160 }}>
						{#if current}
							{#if current.section}<p class="pc-caption">{current.section}</p>{/if}
							<h2 class="pc-sr" id="step-h">Step {step}</h2>
							<p class="instruction">{current.text}</p>
							{#if current.timers.length}
								<ul class="offers" aria-label="Timers for this step">
									{#each current.timers as t, i (i)}
										{@const name = t.label ?? `Step ${step}`}
										<li>
											<button type="button" class="pc-btn" onclick={() => timers.start(name, t.seconds)}>
												<Timer size={16} aria-hidden="true" /><span class="pc-sr">Start timer: </span>{t.label} <span class="pc-num">{stated(t)}</span>
											</button>
										</li>
									{/each}
								</ul>
							{/if}
							{#if current.cue}
								<p class="cue"><CircleCheck size={18} aria-hidden="true" /><span><b>Cue</b> {current.cue}</span></p>
							{/if}
							{#if current.lessons.length}
								<ul class="lessons">
									{#each current.lessons as id (id)}
										<li>
											<a href={lessonHref(id, recipe.id, step)} onclick={(event) => openLesson(event, id)}>
												<LessonThumb {id} />
												<span class="pc-row__body"><span class="pc-row__title">{lessons[id].title}</span><span class="pc-row__meta">{lessons[id].about}</span></span>
												<ChevronRight size={18} aria-hidden="true" />
											</a>
										</li>
									{/each}
								</ul>
							{/if}
							{#if current.clip}
								<a class="pc-btn pc-btn--sm clip" href={current.clip.url} rel="noreferrer"><Play size={14} aria-hidden="true" /><span>{current.clip.title} · {current.clip.publisher}</span></a>
							{/if}
						{:else}
							<h2 class="pc-title" id="step-h">No steps</h2>
							<p class="pc-callout">This recipe has no written steps.</p>
						{/if}
					</div>
				{/key}
				</div>

				{#if recipe.clip && recipe.clip.url !== current?.clip?.url}
					<a class="pc-btn pc-btn--sm clip" href={recipe.clip.url} rel="noreferrer"><Play size={14} aria-hidden="true" /><span>{recipe.clip.title} · {recipe.clip.publisher}</span></a>
				{/if}

				<div class="controls" bind:this={controls}>
					{#if step > 1}
						<a class="pc-btn pc-btn--lg" href={stepUrl(step - 1)} onclick={(event) => onstep(event, step - 1)}><ArrowLeft size={16} aria-hidden="true" />Back</a>
					{/if}
					{#if !last}
						<a class="pc-btn pc-btn--lg pc-btn--primary" href={stepUrl(step + 1)} onclick={(event) => onstep(event, step + 1)}>Next<ArrowRight size={16} aria-hidden="true" /></a>
					{:else}
						<a
							class="pc-btn pc-btn--lg pc-btn--primary"
							href="#cook-done"
							onclick={(e) => {
								e.preventDefault();
								doneSheet.open = true;
							}}><CookingPot size={18} aria-hidden="true" />I cooked this</a
						>
					{/if}
				</div>
			</section>
		</div>

		<aside class="side" aria-labelledby="ing-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="ing-h">Ingredients</h2><span class="pc-sh__meta">{toBuy.length ? `${toBuy.length} to buy` : 'all on hand'}</span></div>
			{@render ingredients()}
		</aside>
	</div>
</article>

<Sheet id="ingredients-sheet" title="Ingredients" bind:open={pantrySheet.open}>
	<p class="pc-section-note top">{toBuy.length ? `${toBuy.length} to buy · checked lines are on hand` : 'Everything counted is on hand.'}</p>
	{@render ingredients()}
</Sheet>

<!-- Cook complete -->
<Sheet id="cook-done" title={receipt ? (receipt.undoneAt ? 'Undone' : receipt.recipeName) : 'I cooked this'} bind:open={doneSheet.open} initiallyOpen={!!receipt || !!message}>
	{#if done}
		<div class="done-form"><Receipt {...done} servings={recipe.servings} {requestId} bind:diaryLink={toDiary} /></div>
	{:else}
		<form class="done-form" method="POST" action="?/complete" use:enhance={complete}>
			<input type="hidden" name="requestId" value={cookId} />
			<input type="hidden" name="step" value={step} />
			<!-- What the diary will get per serving, and on what basis (or why nothing). -->
			<p class="pc-callout nutrition">
				{#if recipe.nutrition.perServing?.kcal != null}
					Per serving: <span class="pc-num">{qty(recipe.nutrition.perServing.kcal)}</span> kcal{recipe.nutrition.perServing.proteinG != null
						? `, ${qty(recipe.nutrition.perServing.proteinG)} g protein`
						: ''}. {recipe.nutrition.label ?? ''}.
				{:else}
					The food diary won't get this: {nutritionGap(recipe.nutrition)}
				{/if}
			</p>
			<div class="pc-fields">
				<label class="pc-field">
					<span>Servings eaten</span>
					<input name="servingsEaten" class="pc-num" inputmode="decimal" autocomplete="off" bind:value={eaten} oninput={keepDraft} required />
				</label>
				<label class="pc-field switch-field">
					<span>Take ingredients out of the pantry</span>
					<input class="pc-switch" type="checkbox" role="switch" name="deductPantry" bind:checked={deduct} onchange={keepDraft} />
				</label>
			</div>
			<p class="pc-section-note">
				{recipe.canLogFood
					? `Logs to today's diary using the recipe's stated nutrition${recipe.servings ? ` (serves ${recipe.servings})` : ''}.`
					: 'You can log it by hand in Food.'}
				Staples and to-taste lines stay in the pantry.
			</p>
			{#if already}
				<p class="pc-callout" role="alert">You recorded cooking this {dayTime(already.at)}.</p>
				<a class="pc-btn pc-btn--lg pc-btn--primary" href={already.href} onclick={(event) => seeReceipt(event, already.href)}>See that one</a>
				<button class="pc-btn pc-btn--lg" name="again" value="1" disabled={saving}>I cooked it again</button>
			{:else}
				{#if unanswered}<p class="error" role="alert">No answer. Save again: it won't be recorded twice.</p>
				{:else if message}<p class="error" role="alert">{message}</p>{/if}
				<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>{saving ? 'Saving…' : 'Save'}</button>
			{/if}
		</form>
	{/if}
</Sheet>

{#if lesson}
	{#key lesson}
		<LessonSheet id={lesson} onclose={() => (lesson = null)}>
			{#snippet header()}<TimerRow {timers} />{/snippet}
		</LessonSheet>
	{/key}
{/if}

<style>
	/* The step numbers stay in view above the step. */
	#cook-step {
		scroll-margin-top: calc(var(--safe-top) + 144px);
	}
	.cook {
		max-width: 72rem;
		min-height: 100dvh;
		margin-inline: auto;
		padding: 0 var(--space-4) calc(var(--space-10) + env(safe-area-inset-bottom, 0px));
	}
	.cook-bar {
		position: sticky;
		top: 0;
		z-index: 15;
		display: grid;
		/* Close, spoken cues, the title, the basket: always one line. */
		grid-template-columns: auto auto minmax(0, 1fr) auto;
		align-items: center;
		gap: var(--space-2);
		margin: 0 calc(var(--space-4) * -1) var(--space-3);
		padding: max(var(--space-2), env(safe-area-inset-top, 0px)) var(--space-2) var(--space-2);
		background: var(--bg);
	}
	.cook-title {
		display: grid;
		min-width: 0;
	}
	.cook-title h1 {
		max-width: 100%;
		overflow: hidden;
		font-size: 16px;
		line-height: 22px;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	.basket {
		position: relative;
	}
	.badge {
		position: absolute;
		top: 4px;
		right: 2px;
		min-width: 18px;
		height: 18px;
		padding: 0 5px;
		border-radius: var(--radius-full);
		background: var(--accent);
		color: var(--on-accent);
		font-size: 11px;
		line-height: 18px;
		font-weight: 700;
		text-align: center;
	}
	.running {
		grid-column: 1 / -1;
		padding-left: var(--space-2);
	}
	.running:not(:has(li)) {
		display: contents;
	}
	.layout {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-6);
	}
	.steps {
		display: flex;
		gap: 6px;
		margin-bottom: var(--space-3);
		/* Room for the ring around the current one. */
		padding: 5px;
		margin-inline: -5px;
		overflow-x: auto;
		scrollbar-width: none;
	}
	.steps > a {
		flex: none;
		display: grid;
		place-items: center;
		width: var(--tap);
		height: var(--tap);
		border-radius: var(--radius-full);
		background: var(--surface);
		box-shadow: var(--shadow-card);
		color: var(--ink-2);
		font-weight: 700;
		text-decoration: none;
	}
	.steps > .is-done {
		background: var(--done-tint);
		box-shadow: none;
		color: var(--done);
	}
	.steps > [aria-current='step'] {
		background: var(--ink);
		box-shadow:
			0 0 0 2px var(--bg),
			0 0 0 4.5px var(--ink);
		color: var(--surface);
		font-size: 18px;
	}
	.offers {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-4);
	}
	.offers .pc-num {
		font-weight: 700;
	}
	.pc-caption ~ .instruction {
		margin-top: var(--space-2);
	}
	.instruction {
		font-size: 22px;
		line-height: 31px;
		font-weight: 500;
		text-wrap: pretty;
	}
	.cue {
		display: flex;
		gap: var(--space-2);
		margin-top: var(--space-4);
		padding: var(--space-3);
		border-radius: var(--radius-md);
		background: var(--done-tint);
		font-size: 14px;
		line-height: 20px;
	}
	.cue :global(svg) {
		flex: none;
		color: var(--done);
	}
	.lessons {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		margin-top: var(--space-4);
	}
	.lessons a {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 68px;
		padding: 6px var(--space-3) 6px 6px;
		border-radius: var(--radius-md);
		background: var(--surface-2);
		color: var(--ink);
		text-decoration: none;
	}
	.lessons a:hover {
		background: var(--surface-3);
	}
	.lessons :global(svg.lucide) {
		flex: none;
		color: var(--ink-3);
	}
	.clip {
		height: var(--tap);
		margin-top: var(--space-3);
		max-width: 100%;
	}
	.clip span {
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.controls {
		display: flex;
		gap: var(--space-2);
		margin-top: var(--space-5);
	}
	/* Next is the big one. */
	.controls .pc-btn {
		width: auto;
	}
	.controls .pc-btn:last-child {
		flex: 1;
	}
	.controls .pc-btn:only-child {
		width: 100%;
	}
	.side {
		display: none;
	}
	.ing {
		min-height: 52px;
	}
	.hot {
		color: var(--accent);
		font-weight: 600;
	}
	.pc-row__trail {
		font-size: 14px;
		font-weight: 600;
		text-align: right;
	}
	.top {
		padding-top: 0;
	}
	.done-form {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.switch-field > span {
		flex: 1;
		color: var(--ink);
	}
	.old {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-3);
	}
	.error {
		color: var(--danger);
		font-size: 13px;
		font-weight: 600;
	}
	@media (min-width: 60rem) {
		.layout {
			grid-template-columns: minmax(0, 1.4fr) minmax(18rem, 1fr);
			align-items: start;
		}
		.side {
			display: block;
			position: sticky;
			top: calc(64px + var(--space-4));
		}
		.side .pc-sh {
			margin-top: 0;
		}
	}
</style>
