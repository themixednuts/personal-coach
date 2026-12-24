<script lang="ts">
	import { tick, untrack } from 'svelte';
	import CueToggle from '#lib/cues/CueToggle.svelte';
	import { say } from '#lib/cues/speaker.svelte.js';
	import { cookStepCue, cueText } from '#lib/cues/templates.js';
	import { enhance, type SubmitFunction } from '$app/forms';
	import { afterNavigate, goto } from '$app/navigation';
	import { ArrowLeft, ArrowRight, Check, ChevronRight, CircleCheck, CookingPot, Play, ShoppingBasket, Timer, X } from '@lucide/svelte';
	import { prefersReducedMotion } from 'svelte/motion';
	import { fly } from 'svelte/transition';
	import { nutritionGap } from '#lib/recipes.js';
	import { lessonHref, lessons, type LessonId } from './lessons/index.js';
	import Lesson from './lessons/Lesson.svelte';
	import LessonThumb from './lessons/LessonThumb.svelte';
	import type { CookReceipt, CookRecipe } from '#lib/server/cooking.js';
	import { capital, unitFor } from '#lib/text.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';

	/**
	 * Full-screen cook mode (v2): one step at a time, big type, controls in thumb reach, what is on
	 * hand line by line, and "I cooked this" (cook complete): food is logged only when the recipe
	 * states its nutrition, and the ingredients come out of the pantry.
	 */
	let {
		recipe,
		requestId,
		receipt = null,
		message = null
	}: { recipe: CookRecipe; requestId: string; receipt?: CookReceipt | null; message?: string | null } = $props();

	const current = $derived(recipe.steps[recipe.step - 1] ?? null);
	const recipeHref = $derived(`/food/recipes/${encodeURIComponent(recipe.id)}`);
	const base = $derived(`${recipeHref}/cook`);
	const stepUrl = (step: number) => `${base}?step=${step}#cook-step`;
	const last = $derived(recipe.step >= recipe.stepCount);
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

	let pantryOpen = $state(false);
	let doneOpen = $state(false);
	$effect(() => {
		if (receipt || message) doneOpen = true;
	});

	// Step timer: client-only countdown for steps with a stated duration.
	let timerEnd = $state<number | null>(null);
	let timerFor = $state<string | null>(null);
	let now = $state(Date.now());
	$effect(() => {
		if (timerEnd === null) return;
		const tick = setInterval(() => (now = Date.now()), 250);
		return () => clearInterval(tick);
	});
	const left = $derived(timerEnd === null ? 0 : Math.max(0, Math.ceil((timerEnd - now) / 1000)));
	const clock = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
	function startTimer(minutes: number) {
		now = Date.now();
		timerEnd = now + minutes * 60_000;
		timerFor = `Step ${recipe.step}`;
		timerStep = recipe.step;
		say('cookTimerStart', cueText('cookTimerStart', { minutes }));
	}

	// ---- Spoken cues (off unless the owner turned them on): the step's own text and timers ----
	let timerStep = $state<number | null>(null);
	$effect(() => {
		const step = current;
		const count = recipe.stepCount;
		if (step) untrack(() => say('cookStep', cookStepCue(step, count)));
	});
	$effect(() => {
		if (timerEnd !== null && left === 0) {
			const due = timerEnd;
			untrack(() => say('cookTimerDone', cueText('cookTimerDone', { number: timerStep ?? recipe.step }), due));
		}
	});

	// Arrow keys move between steps unless the person is typing.
	function onkeydown(event: KeyboardEvent) {
		if (event.metaKey || event.ctrlKey || event.altKey) return;
		if ((event.target as HTMLElement | null)?.closest('input, textarea, select, dialog[open]')) return;
		const target = event.key === 'ArrowRight' ? recipe.next : event.key === 'ArrowLeft' ? recipe.back : null;
		if (!target) return;
		event.preventDefault();
		goto(stepUrl(target), { replaceState: true });
	}
	// Next stays under the keyboard from step to step; on the last one "I cooked this" takes over.
	let controls = $state<HTMLElement>();
	function focusNext() {
		if (document.activeElement && document.activeElement !== document.body) return;
		controls?.querySelector<HTMLElement>('.pc-btn--primary')?.focus({ preventScroll: true });
	}
	afterNavigate(({ from, to }) => {
		if (from?.url.pathname === to?.url.pathname) focusNext();
	});
	async function stopTimer() {
		timerEnd = null;
		await tick();
		focusNext();
	}

	// A lesson opens over the step, so the place, the timers and what was typed all stay.
	let lesson = $state<LessonId | null>(null);
	let lessonOpen = $state(false);
	function openLesson(event: MouseEvent, id: LessonId) {
		if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
		event.preventDefault();
		lesson = id;
		lessonOpen = true;
	}

	let saving = $state(false);
	let toDiary = $state<HTMLElement>();
	const complete: SubmitFunction = () => {
		saving = true;
		return async ({ result, update }) => {
			await update({ reset: false });
			saving = false;
			if (result.type !== 'success') return;
			showToast('Saved. Enjoy.');
			await tick();
			toDiary?.focus();
		};
	};
	const skipText: Record<string, string> = {
		optional: 'optional',
		garnish: 'garnish',
		toTaste: 'to taste',
		staple: 'staple',
		noQuantity: 'no amount',
		noMatchKey: 'not matched',
		notInPantry: 'not in pantry',
		unitMismatch: 'different unit'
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
			<span class="pc-row__meta">{recipe.stepCount ? `Step ${recipe.step} of ${recipe.stepCount}` : 'No steps'}</span>
		</div>
		<a
			class="pc-iconbtn basket"
			href="#ingredients-sheet"
			onclick={(e) => {
				e.preventDefault();
				pantryOpen = true;
			}}
			aria-label="Ingredients, {recipe.ingredients.length} items{toBuy.length ? `, ${toBuy.length} to buy` : ''}"
		>
			<ShoppingBasket size={22} aria-hidden="true" />
			{#if toBuy.length}<span class="badge" aria-hidden="true">{toBuy.length}</span>{/if}
		</a>
		<ol class="progress" aria-hidden="true">
			{#each recipe.steps as s (s.number)}<li class:on={s.number <= recipe.step}></li>{/each}
		</ol>
	</header>

	<div class="layout">
		<div>
			{#if recipe.stepCount > 1}
				<nav class="pc-thumbs steps" aria-label="Steps">
					{#each recipe.steps as s (s.number)}
						<a
							href={stepUrl(s.number)}
							aria-current={s.number === recipe.step ? 'step' : undefined}
							class:is-done={s.number < recipe.step}
							data-sveltekit-noscroll
							data-sveltekit-keepfocus
							aria-label="Step {s.number}{s.number < recipe.step ? ', done' : ''}"
							><span class="pc-num">{s.number}</span></a
						>
					{/each}
				</nav>
			{/if}

			<section id="cook-step" class="pc-card step" aria-labelledby="step-h">
				<div aria-live="polite">
				{#key `${recipe.id}:${recipe.step}`}
					<div in:fly={{ x: prefersReducedMotion.current ? 0 : 8, duration: prefersReducedMotion.current ? 0 : 160 }}>
						{#if current}
							<div class="step-top">
								<p class="pc-caption">Step {recipe.step} of {recipe.stepCount}{current.section ? ` · ${current.section}` : ''}</p>
								{#if current.minutes}
									<button type="button" class="pc-pill pc-pill--soon timing" onclick={() => startTimer(current.minutes ?? 0)}>
										<Timer size={14} aria-hidden="true" /> Start {current.minutes} min
									</button>
								{/if}
							</div>
							<h2 class="pc-sr" id="step-h">Step {recipe.step}</h2>
							<p class="instruction">{current.text}</p>
							{#if current.cue}
								<p class="cue"><CircleCheck size={18} aria-hidden="true" /><span><b>Cue</b> {current.cue}</span></p>
							{/if}
							{#if current.lessons.length}
								<ul class="lessons">
									{#each current.lessons as id (id)}
										<li>
											<a href={lessonHref(id, recipe.id, recipe.step)} onclick={(event) => openLesson(event, id)}>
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
					{#if recipe.back}
						<a class="pc-btn pc-btn--lg" href={stepUrl(recipe.back)} data-sveltekit-noscroll data-sveltekit-keepfocus><ArrowLeft size={16} aria-hidden="true" />Back</a>
					{/if}
					{#if !last && recipe.next}
						<a class="pc-btn pc-btn--lg pc-btn--primary" href={stepUrl(recipe.next)} data-sveltekit-noscroll data-sveltekit-keepfocus>Next<ArrowRight size={16} aria-hidden="true" /></a>
					{:else}
						<a
							class="pc-btn pc-btn--lg pc-btn--primary"
							href="#cook-done"
							onclick={(e) => {
								e.preventDefault();
								doneOpen = true;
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

<Sheet id="ingredients-sheet" title="Ingredients" bind:open={pantryOpen}>
	<p class="pc-section-note top">{toBuy.length ? `${toBuy.length} to buy · checked lines are on hand` : 'Everything counted is on hand.'}</p>
	{@render ingredients()}
</Sheet>

<!-- Cook complete -->
<Sheet id="cook-done" title={receipt ? 'Saved' : 'I cooked this'} bind:open={doneOpen} initiallyOpen={!!receipt || !!message}>
	{#if receipt}
		<dl class="pc-card is-flush">
			<div class="pc-row is-fact">
				<dt class="pc-row__meta">Food diary</dt>
				<dd>{receipt.foodLogged ? `Logged ${qty(receipt.servingsEaten)} ${receipt.servingsEaten === 1 ? 'serving' : 'servings'}` : `Not logged · ${receipt.foodSkippedReason ?? 'nutrition unknown'}`}</dd>
			</div>
			<div class="pc-row is-fact">
				<dt class="pc-row__meta">Pantry</dt>
				<dd>{receipt.deductPantry ? `${receipt.pantryDeducted.length} ${receipt.pantryDeducted.length === 1 ? 'item' : 'items'} used` : 'Left as it was'}</dd>
			</div>
		</dl>
		{#if receipt.pantryDeducted.length}
			<ul class="pc-card is-flush pc-list">
				{#each receipt.pantryDeducted as d (d.position)}
					<li class="pc-row">
						<span class="pc-row__body"><span class="pc-row__title">{d.itemName}</span><span class="pc-row__meta">−{qty(d.deducted)} {d.unit} · {qty(d.remaining)} left</span></span>
					</li>
				{/each}
			</ul>
		{/if}
		{#if receipt.pantrySkipped.length}
			<p class="pc-section-note">Not taken from the pantry: {receipt.pantrySkipped.map((s) => `${s.line} (${skipText[s.reason] ?? s.reason})`).join(', ')}.</p>
		{/if}
		<a class="pc-btn pc-btn--lg pc-btn--primary" bind:this={toDiary} href="/food">Open the diary</a>
	{:else}
		<form class="done-form" method="POST" action="?/complete" use:enhance={complete}>
			<input type="hidden" name="requestId" value={requestId} />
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
					<input name="servingsEaten" type="number" inputmode="decimal" min="0.05" max="50" step="any" value="1" required />
				</label>
				<label class="pc-field switch-field">
					<span>Take ingredients out of the pantry</span>
					<input class="pc-switch" type="checkbox" role="switch" name="deductPantry" checked />
				</label>
			</div>
			<p class="pc-section-note">
				{recipe.canLogFood
					? `Logs to today's diary using the recipe's stated nutrition${recipe.servings ? ` (serves ${recipe.servings})` : ''}.`
					: "Nothing goes to the diary: this recipe doesn't state its nutrition. Log it by hand in Food if you like."}
				Only exact amounts come out of the pantry; staples and to-taste lines stay.
			</p>
			{#if message}<p class="error" role="alert">{message}</p>{/if}
			<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>{saving ? 'Saving…' : 'Save'}</button>
		</form>
	{/if}
</Sheet>

{#snippet timer()}
	<div class="cook-timer" role="timer" aria-label={`Timer${timerFor ? `, ${timerFor}` : ''}`} class:done={left === 0}>
		<span class="pc-caption">{left === 0 ? 'Time' : (timerFor ?? 'Timer')}</span>
		<span class="clock pc-num">{clock(left)}</span>
		<button type="button" class="pc-iconbtn" onclick={stopTimer} aria-label="Stop timer"><X size={18} aria-hidden="true" /></button>
	</div>
{/snippet}

{#if lesson}
	<Sheet id="lesson" title={lessons[lesson].title} bind:open={lessonOpen}>
		{#if lessonOpen}
			<!-- The page under a sheet can't be reached: the running timer comes along, clear of the sliders. -->
			{#if timerEnd !== null}<div class="on-top">{@render timer()}</div>{/if}
			{#key lesson}<Lesson id={lesson} level={3} />{/key}
		{/if}
	</Sheet>
{/if}
{#if timerEnd !== null && !lessonOpen}{@render timer()}{/if}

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
	.progress {
		grid-column: 1 / -1;
		display: flex;
		gap: 3px;
		padding: 0 var(--space-2);
	}
	.progress li {
		flex: 1;
		height: 4px;
		border-radius: var(--radius-full);
		background: var(--surface-3);
	}
	.progress li.on {
		background: var(--done);
	}
	.layout {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-6);
	}
	.steps {
		margin-bottom: var(--space-3);
	}
	.steps > a {
		width: var(--tap);
		height: var(--tap);
		border-radius: var(--radius-full);
		background: var(--surface);
		box-shadow: var(--shadow-card);
		color: var(--ink-2);
		font-weight: 700;
		text-decoration: none;
	}
	.steps > a.is-done {
		background: var(--done);
		box-shadow: none;
		color: var(--surface);
	}
	.steps > a.is-done::after {
		display: none;
	}
	.step-top {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		min-height: 32px;
	}
	.timing {
		height: 32px;
		padding: 0 12px;
		cursor: pointer;
	}
	.instruction {
		margin-top: var(--space-3);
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
	.done-form input[type='number'] {
		appearance: textfield;
		-moz-appearance: textfield;
	}
	.switch-field > span {
		flex: 1;
		color: var(--ink);
	}
	dd {
		margin: 0;
		font-weight: 600;
	}
	.error {
		color: var(--danger);
		font-size: 13px;
		font-weight: 600;
	}
	.cook-timer {
		position: fixed;
		right: var(--space-4);
		bottom: calc(var(--space-4) + env(safe-area-inset-bottom, 0px));
		z-index: 30;
		display: flex;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-2) var(--space-2) var(--space-2) var(--space-4);
		border-radius: var(--radius-full);
		background: var(--ink);
		box-shadow: var(--shadow-float);
		color: var(--surface);
	}
	.cook-timer .pc-caption {
		color: inherit;
		opacity: 0.7;
	}
	.cook-timer.done {
		background: var(--accent);
		color: var(--on-accent);
	}
	.on-top {
		position: sticky;
		top: var(--space-2);
		z-index: 2;
		display: flex;
		justify-content: flex-end;
		pointer-events: none;
	}
	.on-top .cook-timer {
		position: static;
		padding-block: 0;
		pointer-events: auto;
	}
	.clock {
		font-size: 20px;
		font-weight: 700;
	}
	.cook-timer .pc-iconbtn {
		color: inherit;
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
