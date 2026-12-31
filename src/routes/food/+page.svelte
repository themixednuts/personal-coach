<script lang="ts">
	import { applyAction, enhance, type ActionResult, type SubmitFunction } from '$app/forms';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { tick } from 'svelte';
	import { Apple, ChevronLeft, ChevronRight, CookingPot, ScanBarcode, Search, Utensils, X } from '@lucide/svelte';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import { clockTime, dayLabel as dayName, weekdayName } from '#lib/dates.js';
	import AgainRow from '#lib/food/AgainRow.svelte';
	import FoodFields from '#lib/food/FoodFields.svelte';
	import { eatingLeftovers, isUnknown, matching, sayLogged } from '#lib/food/log.js';
	import { eatenText, rangeText } from '#lib/intake.js';
	import HowMuch from '#lib/kitchen/HowMuch.svelte';
	import { due } from '#lib/kitchen/shelf.js';
	import { amountText } from '#lib/kitchen/amounts.js';
	import { overText } from '#lib/supplements/known.js';
	import TakeRow from '#lib/supplements/TakeRow.svelte';
	import { once, postAction } from '#lib/ui/action.js';
	import AskCard from '#lib/ui/AskCard.svelte';
	import BarcodeScanner from '#lib/ui/BarcodeScanner.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { closeSheet, openSheet, sheetAbout } from '#lib/ui/sheet.svelte.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * Food · Diary (StNutrition): energy ring and macro bars against the targets, the day's
	 * foods with their known macros, and Log food (StFoodSheet). Unknown values are never zero.
	 * With food after midnight, the targets are for the time from getting up to going to sleep, and
	 * the calendar day is beside it. Entries have no meal, so the diary is one list.
	 */
	let { data, form }: PageProps = $props();
	let saving = $state(false);
	const draft = $derived(form && 'input' in form ? form.input : null);
	const message = $derived(form && 'message' in form ? form.message : null);
	// Without JavaScript the page itself offers Undo; with it, a toast does.
	const removed = $derived(form && 'removed' in form ? form.removed : null);
	const ask = $derived(form && 'ask' in form ? form.ask : null);
	const problem = $derived(form && 'problem' in form ? form.problem : null);
	const sourceLabels = {
		packageLabel: 'Package label',
		foodDatabase: 'Database',
		estimate: 'Estimate'
	} as const;

	// Day navigation is plain date arithmetic on the URL parameter; the server owns the diary.
	function shift(day: string, by: number) {
		const date = new Date(`${day}T00:00:00Z`);
		date.setUTCDate(date.getUTCDate() + by);
		return date.toISOString().slice(0, 10);
	}
	const utcDay = (day: string) => new Date(`${day}T00:00:00Z`);
	const dayLabel = $derived(dayName(data.day));
	const isToday = $derived(data.day === data.today);
	// The week (Mon–Sun) around the chosen day, as a strip of tappable days.
	const week = $derived.by(() => {
		const d = utcDay(data.day);
		const monday = shift(data.day, -((d.getUTCDay() + 6) % 7));
		return Array.from({ length: 7 }, (_, i) => {
			const day = shift(monday, i);
			const date = utcDay(day);
			return {
				day,
				weekday: new Intl.DateTimeFormat('en-US', { weekday: 'narrow', timeZone: 'UTC' }).format(date),
				name: new Intl.DateTimeFormat('en-US', { weekday: 'long', month: 'long', day: 'numeric', timeZone: 'UTC' }).format(date),
				date: date.getUTCDate()
			};
		});
	});

	// A scanned or typed barcode prefills the sheet; the server looks it up.
	const prefill = $derived(data.lookup && 'prefill' in data.lookup ? data.lookup.prefill : null);
	const lookupMessage = $derived(
		data.lookup && 'notFound' in data.lookup ? data.lookup.notFound : data.lookup && 'failed' in data.lookup ? data.lookup.failed : null
	);
	let logForm = $state<HTMLFormElement>();
	function scanned(code: string) {
		// What the barcode says replaces what was typed.
		logForm?.reset();
		void goto(`?day=${data.day}&barcode=${encodeURIComponent(code)}`, { replace: true, reset: false, persistState: true, state: page.state });
	}
	const found = $derived(prefill?.code ?? '');
	let code = $derived(found);
	// With JavaScript, Look up sends only the barcode, not the half-filled form.
	function lookUp(event: Event) {
		event.preventDefault();
		if (code.trim()) scanned(code.trim());
	}

	const fmt = (n: number, digits = 0) => n.toLocaleString('en-US', { maximumFractionDigits: digits });
	const up = $derived(data.diary.whileUp);
	const nutrients = $derived(up?.nutrients ?? data.diary.nutrients);
	const find = (label: string) => nutrients.find((n) => n.label === label);
	const energy = $derived(find('Calories'));
	const on = $derived(!data.numbersOff);
	const targets = $derived(data.targets);
	/** What is worked out from the owner's data, where they set no target of their own. */
	const aimed = $derived(targets && !targets.ownKcal ? targets.kcal : null);
	const macros = $derived(
		[
			{ n: find('Protein'), name: 'Protein', tone: 'is-protein', target: targets?.proteinG ?? null },
			{ n: find('Fat'), name: 'Fat', tone: 'is-fat', target: null },
			{ n: find('Carbohydrates'), name: 'Carbs', tone: 'is-carbs', target: null }
		]
			.filter((m) => !!m.n)
			.map((m) => ({ ...m, target: m.n!.target ?? m.target }))
	);
	const entries = $derived(data.diary.entries.length);
	/** Nothing in the span the numbers are of. Just after midnight that began the day before. */
	const nothing = $derived(!entries && !nutrients.some((n) => n.known || n.missing));
	const foods = (n: number) => `${n} ${n === 1 ? 'food' : 'foods'}`;
	const share = (known: number | null, target: number | null) => (known === null || !target ? 0 : Math.min(1, known / target));
	// The ring: remaining when the target and every entry's energy are known.
	const ring = $derived.by(() => {
		const e = energy;
		if (nothing && e?.target === null) return { about: false, value: '–', note: 'nothing logged', fill: 0 };
		if (!e || e.known === null || (e.known === 0 && e.missing)) return { about: false, value: 'Unknown', note: entries ? 'energy not on these foods' : 'nothing logged', fill: 0 };
		if (e.target !== null && e.remaining !== null && !e.missing)
			return { about: e.estimated > 0, value: fmt(e.remaining), note: `kcal left of ${fmt(e.target)}`, fill: share(e.known, e.target) };
		return {
			about: e.estimated > 0,
			value: `${e.missing ? '≥ ' : ''}${fmt(e.known)}`,
			note: e.target !== null ? `kcal eaten of ${fmt(e.target)}` : aimed ? `kcal of ${rangeText(aimed)}` : 'kcal eaten',
			fill: share(e.known, e.target ?? aimed?.high ?? null)
		};
	});
	/** One entry's own number, which an estimate only says about. */
	const amount = (entry: (typeof data.diary.entries)[number], n: number | null) =>
		n === null ? '?' : `${n && entry.source === 'estimate' ? 'about ' : ''}${fmt(n)}`;
	const lacking = $derived(Math.max(0, ...nutrients.map((n) => n.missing)));
	/** Of the calendar day, like the list under it. */
	const dayEnergy = $derived(data.diary.nutrients.find((n) => n.label === 'Calories'));
	const kcalTotal = $derived(dayEnergy?.known ?? null);
	const kcal = (n: typeof energy) =>
		!n || n.known === null || (n.known === 0 && n.missing) ? 'energy unknown' : `${eatenText(n, fmt(n.known))} kcal`;
	const upText = $derived.by(() => {
		if (!up) return '';
		if (!isToday) return 'While you were up that day';
		if (!up.wokeAt) return 'Since you woke up, by your usual hours';
		return `Since you woke up${up.day === data.day ? '' : ` on ${weekdayName(up.day)}`} at ${clockTime(up.wokeAt)}`;
	});
	/** What the new day has from before the owner slept, once they have. */
	const beforeSleep = $derived.by(() => {
		if (!up || up.day !== data.day) return null;
		const late = data.diary.entries.filter((entry) => entry.afterMidnight);
		return late.length && late.every((entry) => entry.calories !== null) ? `${late.some((entry) => entry.source === 'estimate') ? 'about ' : ''}${fmt(late.reduce((sum, entry) => sum + (entry.calories ?? 0), 0))}` : null;
	});

	// ---- Log food: a barcode, what was eaten before, a cooked dish, or by hand ----
	let nameInput = $state<HTMLInputElement>();
	let searchInput = $state<HTMLInputElement>();
	const thatDay = $derived(isToday ? undefined : data.day);
	/** How many are listed before anything is typed. */
	const FIRST = 12;
	let typed = $state<string | null>(null);
	const query = $derived((typed ?? data.q).trim());
	const known = $derived(matching(data.again, query));
	const usual = $derived(query || !isToday ? [] : known.filter((food) => food.usualNow));
	/** The next search starts empty. */
	const searched = () => (typed = '');
	/** Something new: its name is enough to log it. */
	const named = $derived({ name: query, portion: '', source: 'estimate' as const, calories: null, proteinG: null, carbsG: null, fatG: null, ofDish: null, times: 0, usualNow: false });
	const others = $derived(known.filter((food) => !usual.includes(food)).slice(0, query ? 30 : FIRST));
	type Tab = 'scan' | 'search' | 'hand' | 'dish';
	/** With nothing eaten before there is nothing to search. */
	const start = $derived<Tab>(data.again.length ? 'search' : 'hand');
	// Opens where the server's answer belongs (also for no-JS).
	let picked = $state<Tab | null>(null);
	const tab = $derived(picked ?? (data.lookup ? 'scan' : message || data.byHand ? 'hand' : start));
	const tabs = $derived([
		['scan', 'Scan'],
		start === 'search' ? ['search', 'Search'] : ['hand', 'By hand'],
		['dish', 'Cooked dish']
	] as const satisfies [Tab, string][]);
	/** With a keyboard the field is ready to type in; on a phone it would cover the list. */
	const focusSearch = () => matchMedia('(pointer: fine)').matches && searchInput?.focus();
	function compose(to: Tab) {
		picked = to;
		if (to === 'search') requestAnimationFrame(focusSearch);
		if (to === 'hand') requestAnimationFrame(() => nameInput?.focus());
	}
	/** By hand goes on with what was typed in the search. */
	function byHand() {
		compose('hand');
		if (nameInput && query && !nameInput.value) nameInput.value = query;
	}
	/** What the targets still leave, when every entry's energy is known. */
	const left = $derived.by(() => {
		if (!on || !isToday) return '';
		const energyLeft = energy?.missing ? null : (energy?.remaining ?? null);
		const protein = find('Protein');
		const proteinLeft = protein && !protein.missing ? (protein.remaining ?? null) : null;
		return [!energyLeft ? null : `${energy?.estimated ? 'about ' : ''}${fmt(energyLeft)} kcal`, proteinLeft ? `${protein?.estimated ? 'about ' : ''}${fmt(proteinLeft)} g protein` : null].filter(Boolean).join(' and ');
	});

	// ---- Correcting an entry ----
	/** A cooked meal, leftovers and shakes are corrected where they were logged. */
	const byOwner = (requestId: string) => !requestId.includes(':');
	const refused = $derived(form && 'notChanged' in form ? form : null);
	const changing = $derived.by(() => {
		const id = sheetAbout('change-food') ?? refused?.changing?.requestId ?? page.url.searchParams.get('change');
		return data.diary.entries.find((entry) => entry.requestId === id && byOwner(entry.requestId)) ?? null;
	});
	const seen = ({ name, portion, source, calories, proteinG, carbsG, fatG, ofDish }: (typeof data.diary.entries)[number]) =>
		({ name, portion, source, calories, proteinG, carbsG, fatG, ofDish });
	const change: SubmitFunction = () => {
		const day = data.day;
		const before = changing;
		return async ({ result, update }) => {
			if (result.type === 'failure') {
				// Fresh first: saving again then goes by what the entry is now. The address stays, and so does the sheet.
				await refreshQuietly('all');
				return applyAction({ ...result, location: location.href });
			}
			if (result.type !== 'success' || !before) return update({ reset: false });
			await closeSheet();
			await refreshQuietly('all');
			const now = data.diary.entries.find((entry) => entry.requestId === before.requestId);
			if (!now) return;
			showToast(`Changed ${now.name}.`, {
				label: 'Undo',
				run: async () => {
					const old = Object.fromEntries(Object.entries(seen(before)).map(([key, value]) => [key, value ?? '']));
					const undone = await postAction(`/food?/change&day=${day}`, { ...old, requestId: before.requestId, was: JSON.stringify(seen(now)) });
					await refreshQuietly('all');
					showToast(undone.type === 'success' ? `${before.name} is as it was.` : "Couldn't undo. Try again.");
				}
			});
		};
	};

	/** How much of a dish they ate, said later or changed. */
	const answer: SubmitFunction = () => async ({ result }) => {
		if (result.type !== 'success') return showToast(notDone(result, "Couldn't save that. Try again."));
		await refreshQuietly('all');
	};

	// ---- Remove, with Undo ----
	let list = $state<HTMLElement>();
	/** The Remove button at a place in the list, or the heading when the list is empty. */
	const buttonAt = (index: number) => {
		const buttons = list?.querySelectorAll<HTMLElement>('.remove') ?? [];
		return buttons[Math.min(index, buttons.length - 1)] ?? document.getElementById('diary-title');
	};
	/** The toast's Undo for a removed entry. */
	const putBack = (day: string, requestId: string, name: string, entry: string) => async () => {
		const result = await postAction(`/food?/restore&day=${day}`, { requestId, entry });
		await refreshQuietly('all');
		if (result.type === 'success') return showToast(`${name} is back.`);
		showToast(result.type === 'failure' && result.data?.problem ? String(result.data.problem) : "Couldn't put the food back. Try again.");
	};
	const remove =
		(requestId: string, name: string, index: number): SubmitFunction =>
		() => {
			const day = data.day;
			return async ({ result }) => {
				if (result.type !== 'success') return showToast(notDone(result, "Couldn't remove the food. Try again."));
				if (result.data?.ask) {
					asked = { requestId, name, index, kind: result.data.ask.kind };
					return void openSheet('put-back');
				}
				await closeSheet();
				await refreshQuietly('all');
				await tick();
				const gone = result.data?.removed as { entry: string } | null;
				if (!gone) return showToast(`${name} was already removed.`);
				showToast(`Removed ${name}.`, {
					label: 'Undo',
					run: putBack(day, requestId, name, gone.entry),
					back: () => buttonAt(index)
				});
			};
		};

	// ---- A cooked meal: what it used can go back too. Asked each time, "Put back" first. ----
	type Asked = { requestId: string; name: string; index: number; kind: 'cook' | 'leftover' };
	let asked = $state.raw<Asked | null>(null);
	const asking = $derived.by((): Asked | null => {
		if (asked || !ask) return asked;
		const index = data.diary.entries.findIndex((entry) => entry.requestId === ask.requestId);
		return index < 0 ? null : { ...ask, name: data.diary.entries[index].name, index };
	});
	const notDone = (result: ActionResult, fallback: string) =>
		result.type === 'failure' && result.status < 500 ? String(result.data?.problem ?? fallback) : fallback;
	const returnIt: SubmitFunction = () => async ({ result }) => {
		if (result.type !== 'success') return showToast(notDone(result, "Couldn't put it back. Try again."));
		await closeSheet();
		await refreshQuietly('all');
		showToast(String(result.data?.putBack));
	};
	const R = 52;
	const C = 2 * Math.PI * R;
</script>

<svelte:head><title>Diary · Food</title></svelte:head>

<div class="page diary">
	<nav class="week" aria-label="Diary date">
		<a class="pc-iconbtn" href={`?day=${shift(data.day, -7)}`} data-sveltekit-noscroll aria-label="Previous week"><ChevronLeft size={20} aria-hidden="true" /></a>
		<ol>
			{#each week as d (d.day)}
				<li>
					<a
						href={`?day=${d.day}`}
						data-sveltekit-noscroll
						data-sveltekit-replacestate
						aria-current={d.day === data.day ? 'date' : undefined}
						aria-label={d.name}
						class:today={d.day === data.today}
					>
						<span class="wd" aria-hidden="true">{d.weekday}</span>
						<span class="dn pc-num" aria-hidden="true">{d.date}</span>
					</a>
				</li>
			{/each}
		</ol>
		<a class="pc-iconbtn" href={`?day=${shift(data.day, 7)}`} data-sveltekit-noscroll aria-label="Next week"><ChevronRight size={20} aria-hidden="true" /></a>
	</nav>

	{#if data.ask}<AskCard {...data.ask} />{/if}
	<div class="day" class:is-plain={!on}>
	{#if on}<section class="pc-card summary" aria-label="{isToday ? 'Today' : dayLabel}: energy and macros">
		<div class="top">
			<div class="pc-ring" style:width="132px" style:height="132px">
				<svg viewBox="0 0 120 120" aria-hidden="true">
					<circle class="pc-ring__track" cx="60" cy="60" r={R} stroke-width="10" />
					{#if ring.fill > 0}
						<circle class="pc-ring__fill is-energy" cx="60" cy="60" r={R} stroke-width="10" stroke-dasharray="{ring.fill * C} {C}" />
					{/if}
				</svg>
				<span class="pc-ring__center">
					{#if ring.about}<span class="ring-note">about</span>{/if}
					<span class="ring-value pc-num" class:is-word={ring.value === 'Unknown'}>{ring.value}</span>
					<span class="ring-note" class:under={ring.about}>{ring.note}</span>
				</span>
			</div>
			<div class="macros">
				{#each macros as m (m.name)}
					{@const n = m.n!}
					{@const none = nothing}
					{@const unknown = none || n.known === null || (n.known === 0 && n.missing > 0)}
					<div class="pc-macro">
						<span class="pc-macro__name">{m.name}</span>
						<span class="pc-macro__val">
							{#if unknown}<span>{none ? '–' : 'unknown'}</span>{:else}{eatenText(n, fmt(n.known ?? 0, 1))}{m.target === null ? ' g' : ''}{/if}{#if m.target !== null}{' '}<span>/ {fmt(m.target)} g</span>{/if}
						</span>
						<span class="pc-bar" class:is-unknown={unknown && !none}>{#if !unknown && m.target}<i class={m.tone} style:width="{share(n.known, m.target) * 100}%"></i>{/if}</span>
					</div>
				{/each}
			</div>
		</div>
		{#if up}
			<dl class="spans">
				<div>
					<dt>{upText}</dt>
					<dd class="pc-num">{kcal(energy)}{#if up.afterMidnight.foods}<small>{kcal(up.afterMidnight.calories)} after midnight</small>{/if}</dd>
				</div>
				<div>
					<dt>{dayLabel}, midnight to midnight</dt>
					<dd class="pc-num">{kcal(dayEnergy)}{#if beforeSleep !== null}<small>{beforeSleep} kcal before you slept</small>{/if}</dd>
				</div>
			</dl>
			{#if targets?.kcal || targets?.proteinG}<p class="pc-section-note spans-note">Your targets go by the time you're up.</p>{/if}
		{/if}
		{#if lacking || !targets?.ownKcal}
			<div class="pc-tags notes">
				{#if lacking}<span class="pc-pill is-note">{foods(lacking)} {lacking === 1 ? 'lacks' : 'lack'} data · totals count known values</span>{/if}
				{#if !targets?.ownKcal}<a class="pc-pill pc-pill--energy" href="/goals/targets">{targets?.kcal ? 'From your own data · how' : targets?.proteinG ? 'Calories not known yet · why' : 'No targets yet · why'}</a>{/if}
			</div>
		{/if}
	</section>{/if}

	{#if isToday}<a class="eat-now" href="/food/now"><Utensils size={18} aria-hidden="true" /><span>What can I eat now?</span><ChevronRight size={18} aria-hidden="true" /></a>{/if}
	<div class="pc-searchrow log-row">
		<a class="pc-search" href="#log-food" onclick={() => compose(start)}><Search size={18} aria-hidden="true" /><span>Log a food</span></a>
		<a class="pc-iconbtn is-filled" href="#log-food" onclick={() => compose('scan')} aria-label="Scan a barcode"><ScanBarcode size={20} aria-hidden="true" /></a>
		<a class="pc-iconbtn is-filled" href="#log-food" onclick={() => compose('dish')} aria-label="Log a cooked dish"><CookingPot size={20} aria-hidden="true" /></a>
	</div>

	{#if data.taking}
		<section class="taking" id="supplements" aria-labelledby="taking-title">
			{#if data.taking.items.length}
				<div class="pc-sh">
					<h2 class="pc-sh__title" id="taking-title">Shakes & supplements</h2>
					<a href="/food/supplements">Change</a>
				</div>
				<ul class="pc-card is-flush pc-list">
					{#each data.taking.items as item (item.id)}<TakeRow {item} from="/food#supplements" numbers={on} />{/each}
				</ul>
				{#each data.taking.over as substance (substance)}<p class="pc-section-note">{overText[substance]}</p>{/each}
			{:else}
				<h2 class="pc-sr" id="taking-title">Shakes & supplements</h2>
				<a class="add-taking" href="/food/supplements">Shakes & supplements<ChevronRight size={16} aria-hidden="true" /></a>
			{/if}
		</section>
	{/if}

	<section id="diary" aria-labelledby="diary-title">
		<div class="pc-sh">
			<h2 class="pc-sh__title" id="diary-title" tabindex="-1">{isToday ? 'Today' : dayLabel}</h2>
			<span class="pc-sh__meta">{foods(entries)}{on && kcalTotal !== null && entries ? ` · ${dayEnergy ? eatenText(dayEnergy, fmt(kcalTotal)) : ''} kcal` : ''}</span>
		</div>
		{#if removed}
			<form class="pc-card undo-row" method="POST" action={`?/restore&day=${data.day}`} role="status">
				<span>Removed {removed.name}.</span>
				<input type="hidden" name="requestId" value={removed.requestId} />
				<input type="hidden" name="entry" value={removed.entry} />
				<button class="pc-btn pc-btn--sm">Undo</button>
			</form>
		{/if}
		{#if problem}<p class="pc-error" role="alert">{problem}</p>{/if}
		{#if data.whole}
			{@const { day, whole } = data.whole}
			<form class="pc-card whole" method="POST" action={`?/whole&day=${data.day}`} use:enhance={once()}>
				<input type="hidden" name="about" value={day} />
				{#if whole === null}
					<p>{day === data.day ? 'Is that everything you ate that day?' : 'Yesterday: is what you logged everything you ate?'}</p>
					<div class="answers">
						<button class="pc-btn pc-btn--sm" name="whole" value="yes">Yes</button>
						<button class="pc-btn pc-btn--sm" name="whole" value="no">Not all of it</button>
					</div>
				{:else}
					<p>{whole ? 'Everything you ate that day.' : 'Not all you ate that day.'}</p>
					<button class="pc-btn pc-btn--sm pc-btn--plain" name="whole" value="">Change</button>
				{/if}
			</form>
		{/if}
		{#if entries}
			<ul class="pc-card is-flush pc-list" bind:this={list}>
				{#each data.diary.entries as entry, index (entry.requestId)}
					{@const none = isUnknown(entry)}
					<li class="pc-row entry">
						<span class="pc-thumb"><Apple size={20} aria-hidden="true" /></span>
						<span class="pc-row__body">
							{#if byOwner(entry.requestId)}
								<a
									class="pc-row__title open"
									href={`?day=${data.day}&change=${entry.requestId}#change-food`}
									data-about={entry.requestId}
									aria-label="{entry.name}, change">{entry.name}</a
								>
							{:else}
								<span class="pc-row__title">{entry.name}</span>
							{/if}
							<span class="pc-row__sub">{[entry.at && clockTime(entry.at), entry.portion, none ? null : sourceLabels[entry.source]].filter(Boolean).join(' · ')}</span>
							{#if on || entry.afterMidnight}<span class="pc-tags">
								{#if entry.afterMidnight}<span class="pc-pill">After midnight</span>{/if}
								{#if on}
								{#if none}
									<span class="pc-pill">Nutrition unknown</span>
								{:else}
									<span class="pc-pill pc-pill--protein">P {amount(entry, entry.proteinG)}</span>
									<span class="pc-pill pc-pill--fat">F {amount(entry, entry.fatG)}</span>
									<span class="pc-pill pc-pill--carbs">C {amount(entry, entry.carbsG)}</span>
								{/if}
								{/if}
							</span>{/if}
						</span>
						{#if on}<span class="pc-row__trail">{amount(entry, entry.calories)} kcal</span>{/if}
						<form method="POST" action={`?/remove&day=${data.day}`} use:enhance={once(remove(entry.requestId, entry.name, index))}>
							<input type="hidden" name="requestId" value={entry.requestId} />
							<button class="pc-iconbtn remove" aria-label="Remove {[entry.name, entry.portion].filter(Boolean).join(', ')}"><X size={16} aria-hidden="true" /></button>
						</form>
						{#if on && entry.ofDish}
							{@const { share, usual } = entry.ofDish}
							{#snippet howMuch()}
								<form class="how-much" method="POST" action={`?/share&day=${data.day}`} use:enhance={once(answer)}>
									<input type="hidden" name="requestId" value={entry.requestId} />
									<HowMuch {usual} said={share} />
								</form>
							{/snippet}
							{#if share === null}{@render howMuch()}{:else}<details class="again how-much"><summary aria-label="Change how much of {entry.name} you ate">Change</summary>{@render howMuch()}</details>{/if}
						{/if}
					</li>
				{/each}
			</ul>
		{:else}
			<div class="pc-empty">
				<span class="pc-empty__icon"><Apple size={24} aria-hidden="true" /></span>
				<p class="pc-empty__title">Nothing logged{isToday ? ' yet' : ''}</p>
				<p class="pc-empty__body">Scan a barcode or enter a food by hand. Leave unknown values blank.</p>
				<div class="pc-actions"><a class="pc-btn pc-btn--primary" href="#log-food" onclick={() => compose(start)}>Log food</a></div>
			</div>
		{/if}
	</section>
	</div>
</div>

<Sheet id="put-back" title="Remove {asking?.name ?? 'it'}?" initiallyOpen={!!ask}>
	{#if asking}
		<div class="choices">
			<form method="POST" action={`?/putBack&day=${data.day}`} use:enhance={once(returnIt)}>
				<button class="pc-btn pc-btn--lg pc-btn--primary" name="requestId" value={asking.requestId}>{asking.kind === 'cook' ? 'Put the ingredients back too' : 'Put the leftovers back too'}</button>
			</form>
			<form method="POST" action={`?/remove&day=${data.day}`} use:enhance={once(remove(asking.requestId, asking.name, asking.index))}>
				<input type="hidden" name="only" value="1" />
				<button class="pc-btn pc-btn--lg" name="requestId" value={asking.requestId}>Only take it out of the diary</button>
			</form>
		</div>
	{/if}
</Sheet>

<Sheet id="change-food" title="Change food" reopens={false} initiallyOpen={!!refused || (!!changing && page.url.searchParams.has('change'))}>
	{#if changing}
		{#key changing.requestId}
			<form class="composer" method="POST" action={`?/change&day=${data.day}`} use:enhance={once(change)}>
				<input type="hidden" name="requestId" value={changing.requestId} />
				<input type="hidden" name="was" value={JSON.stringify(seen(changing))} />
				<FoodFields values={refused?.changing ?? changing} numbers={on} />
				{#if refused}<p class="pc-error" role="alert">{refused.notChanged}</p>{/if}
				<button class="pc-btn pc-btn--lg pc-btn--primary">Save</button>
			</form>
		{/key}
	{:else}
		<p class="pc-callout">This food isn't in your diary any more.</p>
	{/if}
</Sheet>

<Sheet id="log-food" title="Log food" initiallyOpen={!!message || !!data.lookup || !!data.byHand || !!data.q}>
<div class="logger">
	<div class="pc-seg tabs" role="radiogroup" aria-label="How to log">
		{#each tabs as [value, label] (value)}
			<label><input type="radio" name="log-tab" {value} checked={tab === value} onchange={() => compose(value)} />{label}</label>
		{/each}
	</div>

	{#if start === 'search'}
		<div class="panel search">
			<form class="pc-search" role="search" method="GET" action="#log-food" onsubmit={(event) => event.preventDefault()}>
				<input type="hidden" name="day" value={data.day} />
				<Search size={18} aria-hidden="true" />
				<input
					bind:this={searchInput}
					type="search"
					name="q"
					aria-label="Search what you ate before"
					placeholder="Search what you ate before"
					autocomplete="off"
					enterkeyhint="search"
					value={typed ?? data.q}
					oninput={(event) => (typed = event.currentTarget.value)}
				/>
			</form>
			{#if left}<p class="pc-section-note">Left today: {left}.</p>{/if}
			{#if usual.length}
				<section aria-labelledby="usual-h">
					<h3 class="pc-caption" id="usual-h">Often around now</h3>
					<ul class="pc-card is-flush pc-list">
						{#each usual as food (food.name)}<AgainRow {food} day={thatDay} numbers={on} logged={searched} />{/each}
					</ul>
				</section>
			{/if}
			{#if others.length}
				<section aria-labelledby="before-h">
					<h3 class={usual.length ? 'pc-caption' : 'pc-sr'} id="before-h">Eaten before</h3>
					<ul class="pc-card is-flush pc-list">
						{#each others as food (food.name)}<AgainRow {food} day={thatDay} numbers={on} logged={searched} />{/each}
					</ul>
				</section>
			{:else if query}
				<p class="pc-section-note" role="status">You haven't logged this before. Its name is enough.</p>
				<ul class="pc-card is-flush pc-list"><AgainRow food={named} day={thatDay} logged={searched} /></ul>
			{/if}
			<label class="pc-btn pc-btn--lg by-hand"
				><input type="radio" name="log-tab" value="hand" checked={tab === 'hand'} onchange={byHand} />{!query ? 'Something new, by hand' : known.length ? `Log “${query}” by hand` : 'Log it with details'}</label
			>
		</div>
	{/if}

	<div class="panel dish">
		{#if data.leftovers.length}
			<ul class="pc-card is-flush pc-list">
				{#each data.leftovers as item (item.id)}
					{@const keeps = due(item, data.today)}
					<li class="pc-row">
						<span class="pc-row__body">
							<span class="pc-row__title">{item.name}</span>
							<span class="pc-row__sub">{[item.quantity === null ? null : `${amountText({ ...item, quantity: item.quantity })} left`, keeps?.text].filter(Boolean).join(' · ')}</span>
						</span>
						<form method="POST" action={`/food?/eat&day=${data.day}`} use:enhance={eatingLeftovers(item.name, data.day)}>
							<input type="hidden" name="id" value={item.id} />
							<input type="hidden" name="name" value={item.name} />
							<input type="hidden" name="requestId" value={crypto.randomUUID()} />
							<button class="pc-btn" aria-label="Log one serving of {item.name}">Log one</button>
						</form>
					</li>
				{/each}
			</ul>
		{:else}
			<p class="pc-callout">No leftovers in your kitchen. A dish you cook in <a href="/food/cook">Cook</a> is logged at the end, and what is left of it is listed here.</p>
		{/if}
	</div>

	<!-- One form. "Look up" is a GET submit of the same form (the server reads `day` and `barcode`), so it works without JavaScript. -->
	<form
		class="composer"
		bind:this={logForm}
		method="POST"
		action={data.day === data.today ? '?/log' : `?/log&day=${data.day}`}
		use:enhance={({ cancel: stop, formData }) => {
			if (saving) return stop();
			saving = true;
			const name = String(formData.get('name') ?? '');
			const requestId = String(formData.get('requestId') ?? '');
			return async ({ result, update }) => {
				try {
					if (result.type !== 'redirect') await update();
					else {
						await closeSheet();
						await update();
						picked = typed = null;
						sayLogged(name, requestId, result.location);
					}
				} finally {
					saving = false;
				}
			};
		}}
	>
		<!-- Enter presses a form's first button, and that would be Look up. -->
		<button class="pc-sr" tabindex="-1" aria-hidden="true">Add</button>
		<div class="panel scan">
			<BarcodeScanner ondetect={scanned} />
			<div class="pc-field">
				<label for="barcode-code">Barcode</label>
				<input id="barcode-code" name="barcode" inputmode="numeric" autocomplete="off" placeholder="Barcode number" bind:value={code} onkeydown={(event) => event.key === 'Enter' && lookUp(event)} />
				<button class="pc-btn pc-btn--sm" formmethod="GET" formaction="#log-food" formnovalidate onclick={lookUp}>Look up</button>
			</div>
			{#if lookupMessage}<p class="pc-error" role="alert">{lookupMessage}</p>{/if}
			{#if prefill}
				<p class="pc-section-note found" role="status">
					{[prefill.name ? null : 'No name recorded', prefill.brand, prefill.portion].filter(Boolean).join(' · ')}
					{#if prefill.attribution}
						·
						{#if prefill.attribution.url}<a href={prefill.attribution.url} rel="noreferrer">{prefill.attribution.text}</a>{:else}{prefill.attribution.text}{/if}
					{/if}
				</p>
			{/if}
		</div>
		<input type="hidden" name="requestId" value={draft?.requestId ?? data.requestId} />
		<input type="hidden" name="day" value={data.day} />
		{#key prefill?.code ?? data.byHand?.name}
			<FoodFields bind:name={nameInput} values={draft ?? prefill ?? data.byHand ?? {}} numbers={on} />
		{/key}

		{#if message}<p class="pc-error" role="alert">{message}</p>{/if}
		<button class="pc-btn pc-btn--lg pc-btn--primary" type="submit" disabled={saving}>{saving ? 'Adding…' : 'Add'}</button>
	</form>
</div>
</Sheet>

<style>
	/* ---- Week strip ---- */
	.week {
		display: flex;
		align-items: center;
		margin: 0 calc(-1 * var(--space-4)) var(--space-3);
	}
	.week ol {
		flex: 1;
		display: grid;
		grid-template-columns: repeat(7, minmax(0, 1fr));
	}
	.week ol a {
		display: grid;
		justify-items: center;
		gap: 2px;
		padding: var(--space-1) 0;
		border-radius: var(--radius-md);
		color: var(--ink-2);
		text-decoration: none;
	}
	.wd {
		color: var(--ink-3);
		font-size: 11px;
		font-weight: 700;
	}
	.dn {
		display: grid;
		place-items: center;
		width: 36px;
		height: 36px;
		border-radius: var(--radius-full);
		font-weight: 700;
	}
	.week a.today .dn {
		color: var(--accent);
	}
	.week a[aria-current='date'] .dn {
		background: var(--ink);
		color: var(--surface);
	}

	/* Desktop: the summary stays beside the day's foods, with Log food on top of them. */
	@media (min-width: 70rem) {
		.day {
			display: grid;
			grid-template-columns: 25rem minmax(0, 1fr);
			grid-template-rows: auto auto auto 1fr;
			align-items: start;
			gap: 0 var(--space-6);
		}
		.summary {
			position: sticky;
			top: var(--space-6);
			grid-row: 1 / 5;
		}
		.day :is(.log-row, .eat-now) {
			margin-top: 0;
		}
		.day.is-plain {
			display: block;
		}
	}

	/* ---- Summary ---- */
	.top {
		display: flex;
		align-items: center;
		gap: var(--space-5);
	}
	.ring-value {
		display: block;
		font-size: 28px;
		line-height: 32px;
		font-weight: 700;
		letter-spacing: -0.03em;
	}
	.ring-value.is-word {
		color: var(--ink-2);
		font-size: 20px;
	}
	.ring-note {
		display: block;
		max-width: 96px;
		margin: 2px auto 0;
		color: var(--ink-3);
		font-size: 11px;
		line-height: 13px;
		font-weight: 600;
	}
	/* With a line over the number it sits lower, where the ring is narrower. */
	.ring-note.under {
		max-width: 80px;
	}
	.macros {
		flex: 1;
		min-width: 0;
	}
	.spans {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-4);
		padding-top: var(--space-3);
		border-top: 1px solid var(--hairline);
		font-size: 14px;
		line-height: 20px;
	}
	.spans > div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-3);
	}
	.spans dt {
		color: var(--ink-2);
	}
	.spans dd {
		flex: none;
		max-width: 60%;
		font-weight: 600;
		text-align: end;
	}
	.spans small {
		display: block;
		color: var(--ink-2);
		font-size: 13px;
		font-weight: 500;
	}
	.spans-note {
		padding-inline: 0;
	}
	.notes {
		margin-top: var(--space-4);
	}
	.notes a {
		text-decoration: none;
	}
	@media (max-width: 22rem) {
		.top {
			flex-direction: column;
			align-items: stretch;
		}
		.pc-ring {
			align-self: center;
		}
	}

	/* ---- Log row and list ---- */
	.log-row {
		margin-top: var(--space-4);
	}
	.log-row .pc-search {
		color: var(--ink-2);
		text-decoration: none;
		font-size: 16px;
	}
	.add-taking {
		display: flex;
		align-items: center;
		gap: 2px;
		width: fit-content;
		min-height: var(--tap);
		margin-top: var(--space-2);
		padding-inline: var(--space-1);
		color: var(--ink-2);
		font-size: 14px;
		font-weight: 600;
		text-decoration: none;
	}
	.entry {
		flex-wrap: wrap;
		align-items: flex-start;
	}
	.entry .pc-tags {
		margin-top: 6px;
	}
	.entry .pc-row__trail {
		max-width: 5rem;
		padding-top: 2px;
		text-align: right;
	}
	/* Under its entry, as wide as the row. */
	.how-much {
		flex: 1 0 100%;
		min-width: 0;
	}
	.again summary {
		width: fit-content;
		min-height: var(--tap);
		align-content: center;
		color: var(--ink-2);
		font-size: 14px;
		cursor: pointer;
	}
	.remove {
		width: 36px;
		height: 36px;
		margin-top: -6px;
		color: var(--ink-3);
	}
	@media (max-width: 22rem) {
		.entry .pc-thumb {
			display: none;
		}
	}
	.choices {
		display: grid;
		gap: var(--space-2);
	}
	.choices button {
		width: 100%;
	}
	/* A pill reads small and still takes a thumb. */
	.notes a {
		position: relative;
	}
	.notes a::after {
		content: '';
		position: absolute;
		inset: -11px 0;
	}
	.whole {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2) var(--space-3);
		margin-bottom: var(--space-3);
		padding-block: var(--space-2);
		font-size: 14px;
		line-height: 20px;
	}
	.whole .pc-btn {
		min-height: var(--tap);
	}
	.answers {
		display: flex;
		gap: var(--space-2);
	}
	.undo-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-3);
		padding-block: var(--space-2);
	}

	/* ---- Sheet ---- */
	.tabs {
		margin-bottom: var(--space-4);
	}
	.panel {
		display: none;
		gap: var(--space-3);
	}
	.logger:has(input[value='scan']:checked) .panel.scan,
	.logger:has(input[value='search']:checked) .panel.search,
	.logger:has(input[value='dish']:checked) .panel.dish {
		display: grid;
	}
	/* A food from the list or a leftover is one tap: the form is for something new. */
	.logger:has(input:is([value='search'], [value='dish']):checked) > .composer {
		display: none;
	}
	/* The sheet keeps its height while the list gets shorter with every letter. */
	.search {
		align-content: start;
		min-height: min(60dvh, 28rem);
	}
	.search .pc-search {
		height: 48px;
		margin: 0;
	}
	.search .pc-search input {
		appearance: none;
	}
	.search .pc-section-note {
		padding-top: 0;
	}
	.search h3 {
		margin: 0 var(--space-1) var(--space-2);
	}
	.by-hand {
		width: 100%;
		cursor: pointer;
	}
	.by-hand input {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
	.by-hand:has(input:focus-visible) {
		outline: 2.5px solid var(--done);
		outline-offset: 2px;
	}
	/* The whole row opens it; Remove stays on top. */
	.open {
		color: inherit;
		text-decoration: none;
	}
	.open::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.open:focus-visible {
		outline: none;
	}
	.open:focus-visible::after {
		outline: 2.5px solid var(--done);
		outline-offset: -3px;
		border-radius: var(--radius-md);
	}
	.entry form {
		position: relative;
		z-index: 1;
	}
	.dish a {
		color: var(--done);
		font-weight: 600;
	}
	.composer {
		display: grid;
		gap: var(--space-4);
	}
	.found a {
		color: inherit;
	}
	.eat-now {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 48px;
		margin-block: var(--space-3);
		padding: 0 var(--space-4);
		border-radius: var(--radius-md);
		background: var(--surface);
		color: inherit;
		font-weight: 600;
		text-decoration: none;
	}
	.eat-now span {
		flex: 1;
	}
	.eat-now :global(svg) {
		flex: none;
		color: var(--ink-3);
	}
</style>
