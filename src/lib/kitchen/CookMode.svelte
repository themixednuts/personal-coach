<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import CueToggle from '#lib/cues/CueToggle.svelte';
	import { awake, keepAwake } from '#lib/cues/awake.svelte.js';
	import { cues, say } from '#lib/cues/speaker.svelte.js';
	import { cookStepCue } from '#lib/cues/templates.js';
	import { enhance, type SubmitFunction } from '$app/forms';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { ArrowLeft, ArrowRight, Check, ChevronRight, CircleCheck, CookingPot, Play, ShoppingBasket, Timer, X } from '@lucide/svelte';
	import { prefersReducedMotion } from 'svelte/motion';
	import { fly } from 'svelte/transition';
	import { cookedPortion, nutritionGap, wholeDishText } from '#lib/recipes.js';
	import { Alarm } from './alarm.svelte.js';
	import Gather from './Gather.svelte';
	import HowMuch from './HowMuch.svelte';
	import { lessonHref, lessons, type LessonId } from './lessons/index.js';
	import LessonSheet from './lessons/LessonSheet.svelte';
	import LessonThumb from './lessons/LessonThumb.svelte';
	import Listen from './Listen.svelte';
	import { pantryNote, toBuy as missing } from './needs.js';
	import StepNeeds from './StepNeeds.svelte';
	import TimerRow from './TimerRow.svelte';
	import { CookTimers, stated, type TimerChange } from './timers.svelte.js';
	import { CookProgress } from './progress.svelte.js';
	import Receipt from './Receipt.svelte';
	import type { Cook, CookRecipe } from '#lib/server/cooking.js';
	import type { CookCommand } from '#lib/server/voice.js';
	import type { PantryItem } from '#lib/server/pantry.js';
	import { dayTime } from '#lib/dates.js';
	import { capital } from '#lib/text.js';
	import { once, postAction } from '#lib/ui/action.js';
	import { measuredText } from './amounts.js';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { closeSheet, isOpen, openSheet, sheetAbout } from '#lib/ui/sheet.svelte.js';
	import { showToast } from '#lib/ui/toast.svelte.js';

	/**
	 * Full-screen cook mode (v2): first everything it needs, then one step at a time, big type,
	 * controls in thumb reach, and "I cooked this" (cook complete): food is logged only when the
	 * recipe states its nutrition, and the ingredients come out of the pantry. Steps change without
	 * the server, so a lost connection doesn't stop the cooking; where it is gets saved as it goes.
	 */
	let {
		recipe,
		requestId,
		done = null,
		message = null,
		already = null,
		answered = null
	}: {
		recipe: CookRecipe;
		requestId: string;
		/** The finished cook the address names. */
		done?: { cook: Cook; leftovers: readonly PantryItem[]; ranOut: readonly { name: string; listed: boolean }[] } | null;
		message?: string | null;
		/** It was cooked just before: when, and that one's receipt. */
		already?: { at: string; href: string } | null;
		/** How much of it they ate, as they said before being asked about that. */
		answered?: { share: string; had: string; of: string } | null;
	} = $props();

	/** 0 is before the first step: gathering what it needs. */
	const step = $derived(page.state.cookStep ?? recipe.step);
	const current = $derived(recipe.steps[step - 1] ?? null);
	const recipeHref = $derived(`/food/recipes/${encodeURIComponent(recipe.id)}`);
	const base = $derived(`${recipeHref}/cook`);
	const stepUrl = (to: number) => `${base}?step=${to}`;
	const last = $derived(step >= recipe.stepCount);
	const qty = (n: number) => new Intl.NumberFormat('en-US', { maximumFractionDigits: 2 }).format(n);

	const toBuy = $derived(missing(recipe));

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
			// Another tab makes more or less of it.
			if (making === null && saved.scale !== recipe.scale) void refreshQuietly('coach:kitchen');
		}
	);
	const timers = new CookTimers(untrack(() => recipe.cook?.timers), (change) => {
		progress.save(change);
		tabs?.postMessage(change);
	});
	$effect(() => timers.tick());
	/** This browser's other tabs of the cook, so a timer stopped in one stops in all. */
	let tabs: BroadcastChannel | undefined;
	onMount(() => {
		tabs = new BroadcastChannel(`coach:cook:${recipe.id}`);
		tabs.onmessage = (event: MessageEvent<TimerChange | 'made'>) => {
			if (event.data === 'made') void refreshQuietly('coach:kitchen');
			else timers.heard(event.data);
		};
		return () => tabs?.close();
	});

	// ---- Sound, and a screen that stays on ----
	const alarm = new Alarm();
	onMount(() => {
		const letSleep = keepAwake();
		return () => {
			letSleep();
			alarm.stop();
		};
	});
	$effect(() => alarm.ring(timers.ringsAt));
	$effect(() => {
		if (!timers.ringing) return;
		alarm.up();
		// Stopped on another device, it is quiet here too.
		const ask = setInterval(() => {
			if (!progress.waiting) void refreshQuietly('coach:kitchen');
		}, 10_000);
		return () => clearInterval(ask);
	});
	/** Any tap lets the browser make sound, and only once there is something to ring for. */
	const onpointerdown = () => {
		if (timers.all.length) alarm.allow();
	};
	/** How a timer rings is said once a cook: on the step where its first one starts. */
	let noteAt = $state<number | null>(null);
	const noteKey = 'coach:timer-note';
	function startTimer(name: string, seconds: number) {
		if (!timers.all.length && sessionStorage.getItem(noteKey) !== cookId) {
			sessionStorage.setItem(noteKey, cookId);
			noteAt = step;
		}
		alarm.allow();
		timers.start(name, seconds);
	}

	// ---- How much is made ----
	/** Chosen, and on its way to the server, which has the amounts. */
	let making = $state<number | null>(null);
	const scale = $derived(making ?? recipe.scale);
	let sendMaking: ReturnType<typeof setTimeout> | undefined;
	function make(chosen: number) {
		making = chosen;
		// Choosing starts the cook, and an address without a step would go on to its first one.
		if (page.state.cookStep === undefined) void enter(step, true);
		clearTimeout(sendMaking);
		sendMaking = setTimeout(async () => {
			const result = await postAction(`${base}?/progress`, { change: JSON.stringify({ scale: chosen }), requestId: cookId });
			if (making !== chosen) return;
			if (result.type === 'success') {
				tabs?.postMessage('made');
				await refreshQuietly('coach:kitchen');
			}
			else showToast('Couldn’t change how much to make. Try again.');
			if (making === chosen) making = null;
		}, 300);
	}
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
			if (at && at !== (cook?.step ?? 1) && !done) progress.save({ step: at });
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

	const receipt = $derived(done?.cook ?? null);

	// ---- What goes in the diary, as it is typed ----
	let eaten = $state('1');
	const portion = $derived(cookedPortion(recipe, eaten));
	/** All of what is made, when nobody says how many it feeds. */
	const dish = $derived.by(() => {
		const { ofDish } = recipe;
		if (!ofDish) return null;
		const of = (value: number | null) => (value === null ? null : (value * scale) / recipe.scale);
		return { kcal: of(ofDish.calories), proteinG: of(ofDish.proteinG), usual: ofDish.usual };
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
	const enter = (to: number, replace: boolean) => {
		noteAt = null;
		return goto(stepUrl(to), { shallow: true, persistState: true, replace, state: { ...page.state, cookStep: to } });
	};
	function go(to: number, replace = false) {
		void enter(to, replace).then(() => {
			focusNext();
			scrollTo(0, 0);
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
		if (target < 0 || (!target && event.key !== 'ArrowLeft')) return;
		event.preventDefault();
		go(target, true);
	}
	function start(event: MouseEvent) {
		// Looking at the first step starts nothing, but this says so.
		if (!cook && !done) progress.save({ step: 1 });
		onstep(event, 1);
	}

	// ---- Said instead of tapped ----
	let listening = $state(false);
	/** The timers of a step that were started, so saying it again starts the next one. */
	let startedHere = $state<{ step: number; count: number }>({ step: 0, count: 0 });
	const isNamed = (label: string, name: string) => label.toLowerCase().includes(name) || name.includes(label.toLowerCase());
	function oncommand(command: CookCommand) {
		if (isOpen('cook-done') || isOpen('ingredients-sheet')) return;
		if (command.kind === 'next') {
			if (last) return showToast('That was the last step.');
			// The step changes only once the lesson over it has left the history.
			void closeSheet().then(() => {
				if (!step && !cook && !done) progress.save({ step: 1 });
				go(step + 1);
			});
		} else if (command.kind === 'back') {
			if (lesson) void closeSheet();
			else if (step) go(step - 1);
		} else if (command.kind === 'repeat') {
			if (!cues.on) return showToast('Turn on spoken cues to hear the step.');
			if (current) say('cookStep', cookStepCue(current, recipe.stepCount));
		} else if (command.kind === 'startTimer') {
			const offers = current?.timers.map((t) => ({ ...t, name: t.label ?? `Step ${step}` })) ?? [];
			const nth = startedHere.step === step ? startedHere.count : 0;
			const offer = command.name === null ? offers[nth] : offers.find((t) => isNamed(t.name, command.name!));
			if (!offer) return showToast(offers.length ? (command.name === null ? 'Its timers are started.' : `No ${command.name} timer in this step.`) : 'This step has no timer.');
			startedHere = { step, count: offers.indexOf(offer) + 1 };
			startTimer(offer.name, offer.seconds);
			showToast(`${offer.name}: ${stated(offer)}.`);
		} else if (command.kind === 'stopTimer') {
			const named = command.name === null ? timers.up : timers.all.filter((t) => isNamed(t.name, command.name!));
			// "Stop" alone is said to more than timers, so it only ends a ring.
			if (!named.length && timers.all.length) showToast(command.name === null ? 'Nothing is ringing. Say which timer to stop.' : `No ${command.name} timer is running.`);
			for (const t of named) timers.stop(t.id);
		}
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
	const lesson = $derived((sheetAbout('cook-lesson') as LessonId | undefined) ?? null);
	function openLesson(event: MouseEvent, id: LessonId) {
		if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
		event.preventDefault();
		void openSheet('cook-lesson', id);
	}

	let saving = $state(false);
	let justSaved = $state(false);
	/** No answer: it may have been saved. The same press again is the same request. */
	let unanswered = $state(false);
	/** The receipt takes the place of the open sheet. */
	const showReceipt = (href: string) => goto(href, { refreshAll: true, replace: true, persistState: true, state: page.state });
	// Forward to a receipt after a reload brings back its address, but not the receipt itself.
	let asked: string | null = null;
	$effect(() => {
		const named = page.url.searchParams.get('cook');
		if (!named || named === done?.cook.id || named === asked) return;
		asked = named;
		void showReceipt(page.url.href);
	});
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
				sessionStorage.removeItem(`coach:gather:${recipe.id}`);
				await showReceipt(result.location);
				justSaved = true;
				await tick();
				// The receipt from its top, where a screen reader starts too.
				const sheet = document.getElementById('cook-done');
				sheet?.scrollTo(0, 0);
				sheet?.querySelector('h2')?.focus({ preventScroll: true });
			} else if (result.type === 'failure' && result.status < 500) await update({ reset: false });
			else unanswered = true;
			saving = false;
		};
	};
</script>

<svelte:head><title>{timers.up.length ? `Time’s up: ${timers.up[0].name}` : `${recipe.name} · Cook`}</title></svelte:head>
<svelte:window {onkeydown} {onpointerdown} />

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
				{#if i.item && i.amount}<span class="pc-row__trail">{measuredText(i.amount)}</span>{/if}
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
			<span class="pc-row__meta">{listening ? 'Say “next”, “back” or “start timer”' : !step ? `${recipe.stepCount} ${recipe.stepCount === 1 ? 'step' : 'steps'}${recipe.totalMinutes ? ` · ${recipe.totalMinutes} min` : ''}` : recipe.stepCount ? `Step ${step} of ${recipe.stepCount}` : 'No steps'}</span>
		</div>
		<Listen bind:on={listening} deaf={() => alarm.sounding || (cues.on && speechSynthesis.speaking)} {oncommand} />
		<a
			class="pc-iconbtn basket"
			href="#ingredients-sheet"
			aria-label="Ingredients, {recipe.ingredients.length} items{toBuy.length ? `, ${toBuy.length} to buy` : ''}"
		>
			<ShoppingBasket size={22} aria-hidden="true" />
			{#if toBuy.length}<span class="badge" aria-hidden="true">{toBuy.length}</span>{/if}
		</a>
		{#if !lesson}<div class="running"><TimerRow {timers} {alarm} note={noteAt === step} onstop={timerStopped} /></div>{/if}
	</header>

	<div class="layout" class:gathering={!step}>
		<div class="main">
			{#if step && recipe.stepCount > 1}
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
				<form class="old" method="POST" action="?/startOver" use:enhance={once(() => ({ result }) => result.type === 'redirect' ? goto(result.location, { refreshAll: true }) : showToast("Couldn't start over. Try again."))}>
					<span class="pc-section-note">Started {dayTime(old.startedAt)}</span>
					<button class="pc-btn pc-btn--sm" name="cook" value={old.id}>Start over</button>
				</form>
			{/if}
			{#if awake.state === 'unsupported' || awake.state === 'refused'}
				<p class="pc-section-note sleepy">{awake.state === 'unsupported' ? 'This browser can’t keep the screen on, so it may turn off while you cook.' : 'The screen may turn off: your device won’t keep it on now, often to save battery.'}</p>
			{/if}
			{#if !step}
				<section class="gather" aria-labelledby="gather-h">
					<h2 class="pc-title" id="gather-h">Gather first</h2>
					<Gather {recipe} {scale} {cookId} onmake={make} />
				</section>
			{:else}
			<section id="cook-step" class="pc-card step" aria-labelledby="step-h">
				<div aria-live="polite">
				{#key `${recipe.id}:${step}`}
					<div in:fly={{ x: prefersReducedMotion.current ? 0 : 8, duration: prefersReducedMotion.current ? 0 : 160 }}>
						{#if current}
							{#if current.section}<p class="pc-caption">{current.section}</p>{/if}
							<h2 class="pc-sr" id="step-h">Step {step}</h2>
							<p class="instruction">{current.text}</p>
							<StepNeeds {recipe} step={current} />
							{#if current.timers.length}
								<ul class="offers" aria-label="Timers for this step">
									{#each current.timers as t, i (i)}
										{@const name = t.label ?? `Step ${step}`}
										<li>
											<button type="button" class="pc-btn" onclick={() => startTimer(name, t.seconds)}>
												<Timer size={20} aria-hidden="true" /><span class="pc-sr">Start timer: </span>{t.label} <span class="pc-num">{stated(t)}</span>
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
			</section>
			{/if}
			<div class="controls" bind:this={controls}>
				{#if step}
					<a class="pc-btn pc-btn--lg" href={stepUrl(step - 1)} onclick={(event) => onstep(event, step - 1)}><ArrowLeft size={20} aria-hidden="true" />Back</a>
				{/if}
				{#if !step && recipe.stepCount}
					<a class="pc-btn pc-btn--lg pc-btn--primary" href={stepUrl(1)} onclick={start}>Start cooking<ArrowRight size={20} aria-hidden="true" /></a>
				{:else if !last}
					<a class="pc-btn pc-btn--lg pc-btn--primary" href={stepUrl(step + 1)} onclick={(event) => onstep(event, step + 1)}>Next<ArrowRight size={20} aria-hidden="true" /></a>
				{:else}
					<a
						class="pc-btn pc-btn--lg pc-btn--primary"
						href="#cook-done"><CookingPot size={20} aria-hidden="true" />I cooked this</a
					>
				{/if}
			</div>
		</div>

		{#if step}
			<aside class="side" aria-labelledby="ing-h">
				<div class="pc-sh"><h2 class="pc-sh__title" id="ing-h">Ingredients</h2><span class="pc-sh__meta">{toBuy.length ? `${toBuy.length} to buy` : 'all on hand'}</span></div>
				{@render ingredients()}
			</aside>
		{/if}
	</div>
</article>

<Sheet id="ingredients-sheet" title="Ingredients">
	<p class="pc-section-note top">{toBuy.length ? `${toBuy.length} to buy · checked lines are on hand` : 'Everything counted is on hand.'}</p>
	{@render ingredients()}
</Sheet>

<!-- Cook complete -->
<Sheet id="cook-done" title={receipt ? (receipt.undoneAt ? 'Undone' : receipt.recipeName) : 'I cooked this'} initiallyOpen={!!receipt || !!message}>
	{#if done}
		<div class="done-form"><Receipt {...done} {requestId} {justSaved} /></div>
	{:else}
		<form class="done-form" method="POST" action="?/complete" use:enhance={complete}>
			<input type="hidden" name="requestId" value={cookId} />
			<input type="hidden" name="step" value={step} />
			<input type="hidden" name="scale" value={scale} />
			<!-- What the diary will get per serving, and on what basis (or why nothing). -->
			{#if !page.data.numbersOff}<p class="pc-callout nutrition">
				{#if dish}
					{wholeDishText(dish)}, worked out from the ingredients.
				{:else if portion}
					{portion.text}
				{:else}
					The food diary won't get this: {nutritionGap(recipe.nutrition)}
				{/if}
			</p>{/if}
			<div class="pc-fields">
				{#if !dish}<label class="pc-field">
					<span>Servings eaten</span>
					<input name="servingsEaten" class="pc-num" inputmode="decimal" autocomplete="off" bind:value={eaten} required />
				</label>{/if}
				{#if recipe.servings === null && !dish}
					<label class="pc-field">
						<span>Servings it made</span>
						<input name="feeds" class="pc-num" inputmode="decimal" autocomplete="off" placeholder="not known" aria-describedby="feeds-note" />
					</label>
				{/if}
				<label class="pc-field switch-field">
					<span>Take ingredients out of the pantry</span>
					<input class="pc-switch" type="checkbox" role="switch" name="deductPantry" defaultChecked />
				</label>
			</div>
			{#if recipe.servings === null && !dish}
				<p class="pc-section-note" id="feeds-note">The recipe doesn't say how many servings it makes. Say it if you know, and Coach remembers it for next time.</p>
			{/if}
			{#if scale !== 1}
				<p class="pc-section-note">
					You made {recipe.servings ? `${qty(recipe.servings * scale)} servings; the recipe makes ${recipe.servings}` : `${measuredText({ quantity: scale, quantityMax: null, unit: null })} times the recipe`}. The pantry gives up that much, and the diary gets only what you ate.
				</p>
			{/if}
			<p class="pc-section-note">
				{dish || portion?.about
					? "Goes in today's diary as an estimate."
					: recipe.canLogFood
					? `Logs to today's diary using the recipe's stated nutrition${recipe.servings ? ` (serves ${recipe.servings})` : ''}.`
					: 'You can log it by hand in Food.'}
				Staples and to-taste lines stay in the pantry.
			</p>
			{#if already}
				<p class="pc-callout" role="alert">You recorded cooking this {dayTime(already.at)}.</p>
				{#if answered}{#each Object.entries(answered) as [name, value] (name)}<input type="hidden" {name} {value} />{/each}{/if}
				<a class="pc-btn pc-btn--lg pc-btn--primary" href={already.href} onclick={(event) => seeReceipt(event, already.href)}>See that one</a>
				<button class="pc-btn pc-btn--lg" name="again" value="1" disabled={saving}>I cooked it again</button>
			{:else}
				{#if unanswered}<p class="pc-error" role="alert">No answer. Save again: it won't be recorded twice.</p>
				{:else if message}<p class="pc-error" role="alert">{message}</p>{/if}
				{#if dish && !page.data.numbersOff}
					<HowMuch usual={dish.usual} disabled={saving} />
					<button class="pc-btn pc-btn--lg" disabled={saving}>{saving ? 'Saving…' : 'Save, and say it later'}</button>
				{:else}
					<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>{saving ? 'Saving…' : 'Save'}</button>
				{/if}
			{/if}
		</form>
	{/if}
</Sheet>

<LessonSheet id={lesson}>
	{#snippet bar()}<TimerRow {timers} {alarm} />{/snippet}
</LessonSheet>

<style>
	.cook {
		display: flex;
		flex-direction: column;
		max-width: 72rem;
		min-height: 100dvh;
		margin-inline: auto;
		padding: 0 var(--space-4);
	}
	/* The shell keeps room for its tab bar, which cook mode doesn't have. */
	:global(#main:has(> .cook)) {
		padding-bottom: 0;
	}
	.cook-bar {
		position: sticky;
		top: 0;
		z-index: 15;
		display: grid;
		/* Close, spoken cues, the title, the microphone, the basket: always one line. */
		grid-template-columns: auto auto minmax(0, 1fr) auto auto;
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
		grid-column: -2;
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
		padding-inline: var(--space-2);
	}
	.running:not(:has(li)) {
		display: contents;
	}
	.layout {
		flex: 1;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-6);
	}
	.main {
		display: flex;
		flex-direction: column;
		min-width: 0;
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
	.offers .pc-btn {
		height: 56px;
		padding-inline: var(--space-4);
		font-size: 16px;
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
	/* In the same place on every step, however long its text: found without looking. */
	.controls {
		position: sticky;
		bottom: 0;
		z-index: 10;
		display: flex;
		gap: var(--space-2);
		margin: auto calc(var(--space-4) * -1) 0;
		padding: var(--space-3) var(--space-4) calc(var(--space-3) + env(safe-area-inset-bottom, 0px));
		background: linear-gradient(transparent, var(--bg) var(--space-3));
	}
	/* Next is the big one, for a thumb that is wet or holds a spoon. */
	.controls .pc-btn {
		width: auto;
		height: 64px;
		padding-inline: var(--space-5);
		font-size: 18px;
	}
	.gather {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.sleepy {
		margin-bottom: var(--space-3);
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
	@media (min-width: 60rem) {
		.controls {
			margin-top: 0;
		}
		.layout {
			grid-template-columns: minmax(0, 1.4fr) minmax(18rem, 1fr);
			align-items: start;
		}
		.gathering {
			grid-template-columns: minmax(0, 1fr);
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
