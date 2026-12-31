<script lang="ts">
	import { Apple, CalendarDays, ChevronRight, HeartPulse, LayoutGrid, ListChecks, Mic, MonitorSmartphone, PanelTop, SlidersHorizontal, Target, Video, Wallet } from '@lucide/svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { tabById, type Tab } from '#lib/workspaces.js';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	let appearance = $state<string | null>(null);
	const current = $derived(appearance ?? data.appearance);
	const tabs = $derived(data.tabs.map(tabById).filter((t): t is Tab => !!t));

	const setup = [
		{ name: 'Your setup', detail: 'What the app knows about you', href: '/more/setup', icon: ListChecks },
		{ name: 'Goals', detail: 'Training, body and food', href: '/goals', icon: Target },
		{ name: 'Budget', detail: 'Connection for Money', href: '/more/budget', icon: Wallet },
		{ name: 'Voice', detail: 'Speech in Tell the coach', href: '/more/voice', icon: Mic },
		{ name: 'Apple Health', detail: 'What your iPhone sends, and how to set it up', href: '/more/health', icon: HeartPulse },
		{ name: 'iPhone widget', detail: 'Your day on the Home Screen and Lock Screen', href: '/more/widget', icon: LayoutGrid },
		{ name: 'Devices', detail: 'Paired iPhone, Watch and Windows apps', href: '/more/devices', icon: MonitorSmartphone }
	];
	const places = $derived([
		{ name: 'Tab order', detail: tabs.map((t) => t.label).join(', '), href: '#customize', icon: PanelTop },
		{ name: 'My plan', detail: 'Schedule, places, equipment', href: '/train/plan', icon: SlidersHorizontal },
		{ name: 'Ingredient matches', detail: 'USDA nutrition for recipe ingredients', href: '/food/ingredients', icon: Apple },
		{ name: 'Week', detail: '7-day overview', href: '/week', icon: CalendarDays },
		{ name: 'Progress', detail: 'Clips and photos', href: '/train/progress', icon: Video }
	]);

	// Applies at once; the cookie keeps it for the server-rendered first paint.
	async function choose(event: Event) {
		const input = event.currentTarget as HTMLInputElement;
		const form = input.form;
		if (!form) return;
		appearance = input.value;
		const root = document.documentElement;
		if (input.value === 'system') delete root.dataset.appearance;
		else root.dataset.appearance = input.value;
		document
			.querySelector('meta[name="color-scheme"]')
			?.setAttribute('content', input.value === 'system' ? 'light dark' : input.value);
		const response = await fetch(form.action, { method: 'POST', body: new FormData(form), redirect: 'manual' }).catch(
			() => null
		);
		if (!response || (response.type !== 'opaqueredirect' && !response.ok)) showToast("Couldn't update theme. Try again.");
	}
</script>

<svelte:head><title>Settings · Personal Coach</title></svelte:head>

{#snippet rows(items: typeof places)}
	<ul class="pc-card is-flush pc-list">
		{#each items as { name, detail, href, icon: Icon } (href)}
			<li>
				<a class="pc-row" {href}>
					<span class="pc-row__lead"><Icon size={17} aria-hidden="true" /></span>
					<span class="pc-row__body">
						<span class="pc-row__title">{name}</span>
						<span class="pc-row__sub">{detail}</span>
					</span>
					<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
				</a>
			</li>
		{/each}
	</ul>
{/snippet}

<div class="page narrow">
	<PageHeader title="Settings" back={{ href: '/', label: 'Today' }} />

	<nav class="group" aria-label="Setup" data-in-split>{@render rows(setup)}</nav>

	<section class="group" id="appearance" aria-labelledby="appearance-title">
		<h2 class="pc-sh" id="appearance-title">Appearance</h2>
		<form method="POST" action="/more/appearance" class="theme pc-card is-flush">
			<div class="pc-seg" role="radiogroup" aria-labelledby="appearance-title">
				{#each ['system', 'light', 'dark'] as value (value)}
					<label>
						<input type="radio" name="appearance" {value} checked={current === value} onchange={choose} />
						{value[0].toUpperCase() + value.slice(1)}
					</label>
				{/each}
			</div>
			<noscript><button class="pc-btn pc-btn--sm" type="submit">Apply</button></noscript>
		</form>
	</section>

	<nav class="group" aria-label="Also in Personal Coach">{@render rows(places)}</nav>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.group + .group {
		margin-top: var(--space-6);
	}
	.theme {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-2);
	}
	.theme .pc-seg {
		flex: 1;
		display: flex;
	}
	.theme .pc-seg > label {
		flex: 1;
	}
</style>
