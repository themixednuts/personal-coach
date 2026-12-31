<script lang="ts">
	import { untrack } from 'svelte';
	import '../app.css';
	import dmSansLatin from '@fontsource-variable/dm-sans/files/dm-sans-latin-wght-normal.woff2?url';
	import { enhance } from '$app/forms';
	import { beforeNavigate } from '$app/navigation';
	import { navigating, page, updated } from '$app/state';
	import { Check, Moon, Play, Plus, SlidersHorizontal, Sun } from '@lucide/svelte';
	import { finishStep } from '#lib/career/finish.js';
	import Customize from '#lib/shell/Customize.svelte';
	import WhatHappened from '#lib/shell/WhatHappened.svelte';
	import { keepQuery } from '#lib/ui/action.js';
	import { connection, reachable, refreshQuietly } from '#lib/ui/connection.svelte.js';
	import Toaster from '#lib/ui/Toaster.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { followDevice } from '#lib/ui/zone.svelte.js';
	import { LiveWorkout, setLiveWorkout } from '#lib/workout/going.svelte.js';
	import LiveCard from '#lib/workout/LiveCard.svelte';
	import { globalToolNames, useWebMcp } from '#lib/webmcp/use.svelte.js';
	import { lensFor, subTabs, tabById } from '#lib/workspaces.js';
	import type { LayoutProps } from './$types.js';

	let { children, data }: LayoutProps = $props();

	// WebMCP: the app's actions as tools for an in-browser assistant, only where the browser has one.
	useWebMcp(() => globalToolNames);

	const path = $derived(page.url.pathname);
	// Cook mode hides the shell entirely.
	const immersive = $derived(/^\/food\/recipes\/[^/]+\/cook$/.test(path));
	// A workout hides the tab bar and + on a phone and keeps the side bar on desktop (StSession).
	const workout = $derived(path === '/train/workout');
	// Every other screen shows the workout in progress in a bar above the tabs. Train's own card is it.
	const live = setLiveWorkout(
		new LiveWorkout(
			() => ({ workout: data.primary.workout, now: data.clock.now }),
			() => workout
		)
	);
	/** Today shows it itself: one that was left, or as its top card when nothing is planned before it. A rest needs its clock. */
	const onToday = $derived(
		path === '/' &&
			(!!live.endedAt || (!live.stand?.rest && data.agenda?.ideas[0]?.id === 'workout' && !data.agenda.nextActionId && !data.agenda.evening?.blocks.length))
	);
	const bar = $derived(!workout && path !== '/train' && !onToday);
	const lens = $derived(lensFor(path));
	const area = $derived(lens ? tabById(lens) : undefined);
	const subs = $derived((lens && subTabs[lens]) || []);
	// Tab roots get the large title (and sub-tabs); deeper screens bring their own navbar.
	const root = $derived(path === '/' || path === area?.href || subs.some((s) => s.href === path));
	// On phones an open Today item (`?item=`), lead (`?lead=`) or workout (`?session=`) is its own screen with a back link.
	// One that's gone (a finished step, a deleted lead) leaves the screen itself.
	const stages = $derived((page.data.summary as { stages?: { leads: { id: string }[] }[] } | undefined)?.stages ?? []);
	const itemOpen = $derived(
		(path === '/' && !!data.agenda?.blocks.some((b) => b.id === page.url.searchParams.get('item'))) ||
			(path === '/career' && stages.some((s) => s.leads.some((l) => l.id === page.url.searchParams.get('lead')))) ||
			(path === '/train/history' && page.url.searchParams.has('session'))
	);
	let finishing = $state(false);

	/**
	 * Each area's primary button is its own action (owner, Dec 10): Today asks "What happened?",
	 * Train starts or continues the workout, Food logs food, Pantry adds to the pantry, Money adds
	 * a cash entry (bank review comes with the budget), Career marks the next step done. Any other
	 * screen asks "What happened?", as the side bar does. It has its own place in the tab bar: a
	 * button that floats covers whatever scrolls under it.
	 */
	const primary = $derived.by(() => {
		if (path === '/train')
			return data.primary.workout
				? { kind: 'link' as const, href: '/train/workout', label: 'Continue workout', icon: Play }
				: { kind: 'form' as const, action: '/train?/start', label: 'Start workout', icon: Play };
		if (path === '/food' || path === '/food/cook' || path === '/food/dinners') return { kind: 'link' as const, href: '/food#log-food', label: 'Log food', icon: Plus };
		if (path === '/food/pantry') return { kind: 'link' as const, href: '#add-item', label: 'Add to pantry', icon: Plus };
		if (path === '/money') return { kind: 'link' as const, href: '#cash-amount', label: 'Add a cash entry', icon: Plus };
		// On an open lead it would finish some other lead's step.
		if (path === '/career' && !itemOpen)
			return data.primary.careerStep
				? {
						kind: 'step' as const,
						action: '/career?/done',
						label: `Done: ${data.primary.careerStep.text}`,
						icon: Check,
						step: data.primary.careerStep,
						fields: { id: data.primary.careerStep.leadId, text: data.primary.careerStep.text }
					}
				: { kind: 'link' as const, href: '/career#add-lead', label: 'Add a lead', icon: Plus };
		return { kind: 'link' as const, href: '#what-happened', label: 'What happened?', icon: Plus };
	});

	/** A button that leads to a field puts you in it, with the keyboard up. */
	function focusField(event: MouseEvent) {
		const field = document.getElementById((event.currentTarget as HTMLAnchorElement).hash.slice(1));
		if (!(field instanceof HTMLInputElement)) return;
		event.preventDefault();
		field.focus();
		field.scrollIntoView({ block: 'center' });
	}

	// Theme: the cookie when set, else the system's. JavaScript switches without a reload.
	let systemDark = $state(false);
	let appearance = $state<'system' | 'light' | 'dark'>('system');
	$effect.pre(() => {
		appearance = data.appearance;
	});
	$effect(() => {
		const query = matchMedia('(prefers-color-scheme: dark)');
		systemDark = query.matches;
		const change = () => (systemDark = query.matches);
		query.addEventListener('change', change);
		return () => query.removeEventListener('change', change);
	});
	const dark = $derived(appearance === 'dark' || (appearance === 'system' && systemDark));
	const nextTheme = $derived(dark ? 'light' : 'dark');

	async function switchTheme(event: SubmitEvent) {
		event.preventDefault();
		const next = nextTheme;
		appearance = next;
		document.documentElement.dataset.appearance = next;
		document.querySelector('meta[name="color-scheme"]')?.setAttribute('content', next);
		const body = new FormData();
		body.set('appearance', next);
		const kept = await fetch('/more/appearance', { method: 'POST', body, headers: { accept: 'application/json' } }).then(
			(answer) => answer.ok,
			() => false
		);
		if (!kept) showToast(`${next === 'dark' ? 'Dark' : 'Light'} for now. It couldn't be saved.`);
	}

	// Keep Today and the tab statuses current: every minute, when the app returns, and soon after a
	// refresh that got no answer. On a new day everything reloads, since every screen has a "today",
	// and so it does when the device is in another time zone.
	$effect(() => {
		let timer: ReturnType<typeof setTimeout>;
		let running = false;
		let elsewhere = false;
		const refresh = async () => {
			// After an update this page's code is too old for what the server sends. The next link loads it anew.
			if (document.visibilityState !== 'visible' || running || updated.current) return;
			running = true;
			clearTimeout(timer);
			look();
			const day = data.clock.date;
			const answered = await refreshQuietly(elsewhere ? 'all' : 'coach:agenda');
			if (answered && !elsewhere && day && data.clock.date && data.clock.date !== day) await refreshQuietly('all');
			if (answered) elsewhere = false;
			running = false;
			timer = setTimeout(refresh, answered ? 60_000 : 10_000);
		};
		const look = () => {
			if (untrack(followDevice)) elsewhere = true;
		};
		look();
		timer = setTimeout(refresh, elsewhere ? 0 : 60_000);
		const lost = () => void reachable();
		// What is saved gets the time zone the device is in now, not the one the page began in.
		document.addEventListener('submit', look, true);
		document.addEventListener('visibilitychange', refresh);
		addEventListener('online', refresh);
		addEventListener('offline', lost);
		return () => {
			clearTimeout(timer);
			document.removeEventListener('submit', look, true);
			document.removeEventListener('visibilitychange', refresh);
			removeEventListener('online', refresh);
			removeEventListener('offline', lost);
		};
	});

	// A screen that takes a while says it is on its way; a quick one shows nothing.
	let waiting = $state(false);
	$effect(() => {
		if (!navigating.to) return;
		const timer = setTimeout(() => (waiting = true), 400);
		return () => {
			clearTimeout(timer);
			waiting = false;
		};
	});

	// Without a connection a link would lead to the browser's own error page, away from this one.
	// A sheet or the next step of a cook is already here.
	beforeNavigate(({ cancel, willUnload, shallow, to }) => {
		if (willUnload || shallow) return;
		if (navigator.onLine) {
			// The app was updated while this page was open: load the next one whole, with the new code.
			if (updated.current && to) location.href = to.url.href;
			return;
		}
		cancel();
		connection.lost = true;
		showToast('No connection. This screen stays open.');
	});
</script>

<svelte:head>
	<link rel="preload" href={dmSansLatin} as="font" type="font/woff2" crossorigin="anonymous" />
</svelte:head>

<svelte:document onsubmitcapture={keepQuery} />

<a class="skip-link" href="#main">Skip to content</a>

{#snippet tools()}
	<div class="pc-top__end">
		<form method="POST" action="/more/appearance" onsubmit={switchTheme}>
			<input type="hidden" name="appearance" value={nextTheme} />
			<input type="hidden" name="to" value={path + page.url.search} />
			<button class="pc-iconbtn is-filled" aria-label="Switch to {nextTheme}">
				{#if dark}<Sun size={20} aria-hidden="true" />{:else}<Moon size={20} aria-hidden="true" />{/if}
			</button>
		</form>
		<a class="pc-iconbtn is-filled" href="/more" aria-label="Settings"><SlidersHorizontal size={20} aria-hidden="true" /></a>
	</div>
{/snippet}

{#if immersive}
	<main id="main" tabindex="-1">{@render children()}</main>
{:else}
	<div class="app" class:root class:workout class:going={live.workout && bar}>
		<!-- Desktop: the five areas down the side, Capture at the bottom. -->
		<nav class="side" aria-label="Areas">
			<a class="brand" href="/"><span class="mark" aria-hidden="true">PC</span>Personal Coach</a>
			{#each data.tabs as id (id)}
				{@const tab = tabById(id)}
				{@const status = data.status[id]}
				{#if tab}
					<a class="item" href={tab.href} aria-current={lens === id ? 'page' : undefined}>
						<tab.icon size={20} aria-hidden="true" />
						{tab.label}
						{#if status}<span class="meta" class:is-soon={status.hot}>{status.text}</span>{/if}
					</a>
				{/if}
			{/each}
			<a class="pc-btn pc-btn--lg pc-btn--primary capture" href="#what-happened"><Plus size={18} aria-hidden="true" />What happened?</a>
		</nav>

		<div class="main">
			{#if root}
				<header
					class="pc-top"
					class:item-open={itemOpen}
				>
					<div class="pc-top__row">
						<p class="pc-top__date">{data.clock.date}</p>
						{@render tools()}
					</div>
					<div class="title">
						<h1 class="pc-large-title">{area?.label}</h1>
					</div>
				</header>
				{#if subs.length}
					<nav class="pc-toptabs" aria-label="{area?.label} sections">
						{#each subs as sub (sub.href)}
							{@const count = (page.data.subCounts as Record<string, number> | null | undefined)?.[sub.href]}
							<a href={sub.href} aria-current={path === sub.href ? 'page' : undefined}
								>{sub.label}{#if count !== undefined}<span class="pc-num" aria-hidden="true">{count}</span><span class="pc-sr">, {count} items</span>{/if}</a
							>
						{/each}
					</nav>
				{/if}
			{/if}
			<div role="status">
				{#if connection.lost}<p class="pc-lost">No connection. Showing what was loaded{data.clock.time ? ` at ${data.clock.time}` : ''}.</p>{/if}
			</div>
			<main id="main" tabindex="-1">{@render children()}</main>
		</div>

		{#if bar}<div class="going-on"><LiveCard {live} /></div>{/if}

		<!-- Phones: five tabs and the screen's own action beside them. -->
		<div class="pc-tabbar">
		<nav class="tabs" aria-label="Tabs">
			{#each data.tabs as id (id)}
				{@const tab = tabById(id)}
				{@const status = data.status[id]}
				{#if tab}
					<a class="pc-tab" href={tab.href} aria-current={lens === id ? 'page' : undefined}>
						<tab.icon size={22} strokeWidth={lens === id ? 2.4 : 1.9} aria-hidden="true" />
						{tab.label}
						{#if status?.badge}<span class="pc-tab__badge" aria-label="{status.badge} due">{status.badge}</span>{/if}
					</a>
				{/if}
			{/each}
		</nav>
		<section class="quick" aria-label="Quick action">
		{#snippet fields(entries: Record<string, string>)}
			{#each Object.entries(entries) as [name, value] (name)}<input type="hidden" {name} {value} />{/each}
			<input type="hidden" name="requestId" value={crypto.randomUUID()} />
		{/snippet}
		{#if primary.kind === 'step'}
			<form method="POST" action={primary.action} use:enhance={finishStep(primary.step, (is) => (finishing = is))}>
				{@render fields(primary.fields)}
				<button class="pc-quick" aria-label={primary.label} disabled={finishing}><primary.icon size={24} strokeWidth={2.2} aria-hidden="true" /></button>
			</form>
		{:else if primary.kind === 'form'}
			<form method="POST" action={primary.action}>
				{@render fields({})}
				<button class="pc-quick" aria-label={primary.label}><primary.icon size={24} strokeWidth={2.2} aria-hidden="true" /></button>
			</form>
		{:else}
			<a class="pc-quick" href={primary.href} aria-label={primary.label} onclick={focusField}><primary.icon size={24} strokeWidth={2.2} aria-hidden="true" /></a>
		{/if}
		</section>
		</div>
	</div>
	<WhatHappened expected={data.expected} usual={data.usual} />
	<Customize tabs={data.tabs} />
{/if}

<div role="status">
	{#if waiting}<div class="waiting"></div><span class="pc-sr">Loading</span>{/if}
</div>
<Toaster />

<style>
	main:focus {
		outline: none;
	}
	main {
		min-width: 0;
		padding-bottom: var(--tabbar);
	}
	.waiting {
		position: fixed;
		inset: 0 0 auto;
		z-index: 45;
		height: 3px;
		background: var(--accent);
		transform-origin: left;
		animation: waiting 6s cubic-bezier(0.1, 0.7, 0.3, 1) both;
	}
	@keyframes waiting {
		from {
			transform: scaleX(0);
		}
		to {
			transform: scaleX(0.92);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.waiting {
			animation: none;
		}
	}
	.title {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-3);
	}
	.pc-large-title {
		margin: var(--space-1) 0 var(--space-2);
	}
	.root .pc-toptabs + [role='status'] + main {
		padding-top: var(--space-4);
	}
	.pc-lost {
		margin: var(--space-3) var(--gutter) 0;
		padding: var(--space-2) var(--space-4);
		border-radius: var(--radius-sm);
		background: var(--surface-2);
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
		font-weight: 600;
	}
	.root main {
		padding-top: var(--space-2);
	}
	.side {
		display: none;
	}
	@media not (min-width: 60rem) {
		/* The open item has its own title; the screen's stays for screen readers. */
		.pc-top.item-open {
			position: absolute;
			width: 1px;
			height: 1px;
			padding: 0;
			overflow: hidden;
			clip-path: inset(50%);
		}
		.pc-top.item-open .pc-top__row {
			display: none;
		}
	}
	.pc-tabbar {
		position: fixed;
		right: 0;
		bottom: 0;
		left: 0;
		z-index: 20;
		display: grid;
		grid-template-columns: minmax(0, 1fr) 60px;
		height: calc(var(--tabbar) - 26px + max(env(safe-area-inset-bottom, 0px), var(--space-3)));
		padding: 6px var(--space-2) max(env(safe-area-inset-bottom, 0px), var(--space-3));
		background: var(--surface);
		box-shadow: var(--shadow-bar);
	}
	/* Above the tabs, and the screen's end scrolls clear of it. */
	.going-on {
		position: fixed;
		right: var(--space-2);
		bottom: calc(var(--tabbar) - 26px + max(env(safe-area-inset-bottom, 0px), var(--space-3)) + var(--space-2));
		left: var(--space-2);
		z-index: 19;
		container-type: inline-size;
		border-radius: var(--radius-md);
		box-shadow: var(--shadow-float);
	}
	.going-on:empty {
		display: none;
	}
	.going main {
		padding-bottom: calc(var(--tabbar) + 68px);
	}
	:global(:root:has(.app.going)) {
		scroll-padding-bottom: calc(var(--tabbar) + 68px + var(--space-6));
	}
	.tabs {
		display: grid;
		grid-template-columns: repeat(5, minmax(0, 1fr));
	}
	.quick {
		display: grid;
		place-items: center end;
	}
	.workout .pc-tabbar {
		display: none;
	}
	.workout main {
		padding-bottom: 0;
	}
	.pc-tab {
		position: relative;
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: 3px;
		min-height: var(--tap);
		color: var(--ink-3);
		font-size: 11px;
		line-height: 14px;
		font-weight: 600;
		text-align: center;
		text-decoration: none;
	}
	.pc-tab[aria-current='page'] {
		color: var(--ink);
	}
	.pc-tab__badge {
		position: absolute;
		top: 0;
		left: calc(50% + 6px);
		min-width: 18px;
		height: 18px;
		padding: 0 5px;
		border-radius: var(--radius-full);
		background: var(--accent);
		color: var(--on-accent);
		font-size: 11px;
		line-height: 18px;
		font-weight: 700;
		font-variant-numeric: tabular-nums;
	}
	.pc-quick {
		display: grid;
		place-items: center;
		width: 48px;
		height: 48px;
		border-radius: var(--radius-full);
		background: var(--ink);
		color: var(--surface);
		transition: transform 0.2s var(--ease);
	}
	.pc-quick:hover {
		opacity: 0.92;
	}
	.pc-quick:active {
		transform: scale(0.94);
	}
	/* A phone on its side: one low row, with each label beside its icon. */
	@media (max-height: 30rem) and (max-width: 59.999rem) {
		.pc-tabbar {
			height: calc(48px + env(safe-area-inset-bottom, 0px));
			padding: 0 max(env(safe-area-inset-right, 0px), var(--space-4)) env(safe-area-inset-bottom, 0px) max(env(safe-area-inset-left, 0px), var(--space-4));
		}
		.going-on {
			right: max(env(safe-area-inset-right, 0px), var(--space-4));
			bottom: calc(48px + env(safe-area-inset-bottom, 0px) + var(--space-2));
			left: auto;
			width: min(26rem, 60%);
		}
		.pc-tab {
			flex-direction: row;
			gap: var(--space-2);
			font-size: 13px;
		}
		.pc-tab__badge {
			position: static;
		}
		.pc-quick {
			width: 40px;
			height: 40px;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.pc-quick {
			transition: none;
		}
	}

	/* ---------- Desktop: the side bar replaces the tab bar and the + ---------- */
	@media (min-width: 60rem) {
		.app {
			display: grid;
			grid-template-columns: var(--side-w) minmax(0, 1fr);
			min-height: 100dvh;
		}
		.pc-tabbar {
			display: none;
		}
		main {
			padding-bottom: var(--space-10);
		}
		.side {
			position: sticky;
			top: 0;
			display: flex;
			flex-direction: column;
			gap: 2px;
			height: 100dvh;
			padding: var(--space-5) var(--space-3);
			background: var(--surface);
			box-shadow: 1px 0 0 var(--hairline);
		}
		.brand {
			display: flex;
			align-items: center;
			gap: var(--space-2);
			padding: 0 var(--space-3) var(--space-5);
			color: var(--ink);
			font-size: 16px;
			font-weight: 700;
			text-decoration: none;
		}
		.mark {
			display: grid;
			place-items: center;
			width: 28px;
			height: 28px;
			border-radius: var(--radius-full);
			background: var(--ink);
			color: var(--surface);
			font-size: 12px;
			font-weight: 700;
		}
		.item {
			display: flex;
			align-items: center;
			gap: var(--space-3);
			height: var(--tap);
			padding: 0 var(--space-3);
			border-radius: var(--radius-sm);
			color: var(--ink-2);
			font-size: 15px;
			font-weight: 600;
			text-decoration: none;
		}
		.item:hover,
		.item[aria-current='page'] {
			background: var(--surface-2);
			color: var(--ink);
		}
		.meta {
			margin-left: auto;
			color: var(--ink-3);
			font-size: 12px;
			font-weight: 700;
			font-variant-numeric: tabular-nums;
		}
		.meta.is-soon {
			color: var(--accent);
		}
		.capture {
			margin-top: auto;
		}
		/* In the side bar, over its button. */
		.going-on {
			right: auto;
			bottom: calc(var(--space-5) + 52px + var(--space-3));
			left: var(--space-3);
			width: calc(var(--side-w) - 2 * var(--space-3));
			box-shadow: none;
		}
		.going main {
			padding-bottom: var(--space-10);
		}
		.pc-top {
			padding: var(--space-4) var(--space-8) var(--space-2);
		}
		.pc-toptabs {
			padding: 0 var(--space-8);
		}
		.pc-lost {
			margin-inline: var(--space-8);
		}
		.root main {
			padding-top: var(--space-6);
		}
	}
	/* Last, over the current item's own colours at either width. */
	@media (forced-colors: active) {
		:is(.pc-tab, .item)[aria-current='page'] {
			background: Highlight;
			color: HighlightText;
			forced-color-adjust: none;
		}
	}
</style>
