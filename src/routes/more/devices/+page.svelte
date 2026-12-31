<script lang="ts">
	/**
	 * Settings > Devices: pair an iPhone, Watch or Windows app with a short-lived code, see what's
	 * paired, and remove one. The keys for Apple Health data and the iPhone widget are listed too, and
	 * created on their own screens. The code is a secret that coach-server sends once: it stays in this
	 * component, out of the URL, the title and every tool, and is dropped once it stops working.
	 *
	 * Without JavaScript the code shows in the answer to the post, and "Check if it paired" says
	 * what became of it.
	 */
	import { enhance, type SubmitFunction } from '$app/forms';
	import { Bell, Check, ChevronDown, HeartPulse, LayoutGrid, Monitor, MonitorSmartphone, Smartphone, Timer, Watch } from '@lucide/svelte';
	import { tick, untrack } from 'svelte';
	import {
		codeState,
		codeTries,
		lastUsed,
		pairedOn,
		platformLabel,
		timeLeft,
		type Device,
		type DeviceList
	} from '#lib/devices.js';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import { clockTime, dayTime, fullDate } from '#lib/dates.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { unfolded } from '#lib/ui/unfolded.js';
	import { timerNote } from '#lib/workout/lock-screen.js';
	import { turnedOff } from '#lib/workout/notify.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();

	type Tracked = { expiresAt: string; code: string | null; lastAttemptsLeft: number | null; replaced?: true };
	const icons = { iphone: Smartphone, watch: Watch, windows: Monitor, appleHealth: HeartPulse, widget: LayoutGrid };

	// The newest answer: the load's, or one from `./status` or a press. Not an overridden derived:
	// the shell refreshes itself every minute, which would bring the load's old answer back.
	let latest = $state.raw<typeof data.answer | null>(null);
	const answer = $derived(latest && latest.now >= data.answer.now ? latest : data.answer);
	const list = $derived(answer.kind === 'ready' ? answer.list : null);

	/** The code this page follows: the one just created, or the open one it can't show. */
	let tracked = $state<Tracked | null>(
		untrack(() => {
			const created = form?.created;
			if (created) return { expiresAt: created.expiresAt, code: created.code, lastAttemptsLeft: null };
			const expiresAt =
				data.check ?? (data.answer.kind === 'ready' ? data.answer.list.pairing?.expiresAt : null);
			return expiresAt ? { expiresAt, code: null, lastAttemptsLeft: null } : null;
		})
	);

	// The server's clock: exact on the first paint, then carried on by this browser's.
	let now = $state(untrack(() => (data.answer.now)));
	let ahead = 0;
	let hydrated = $state(false);
	$effect(() => {
		ahead = answer.now - Date.now();
		now = answer.now;
		hydrated = true;
	});

	const code = $derived(tracked && list ? codeState(tracked.expiresAt, list, now, tracked.lastAttemptsLeft) : null);
	const waiting = $derived(code?.kind === 'open' || code?.kind === 'replaced');
	const openUntil = $derived(waiting ? (list?.pairing?.expiresAt ?? null) : null);
	const shown = $derived(code?.kind === 'open' ? (tracked?.code ?? null) : null);

	const afterwards: Record<Device['platform'], string> = {
		iphone: 'to use it again, pair it with a new code.',
		watch: 'to use it again, pair it with a new code.',
		windows: 'to use it again, pair it with a new code.',
		appleHealth: 'whatever sends your Apple Health data then needs a new key.',
		widget: 'the widget forgets what it showed. To use it again, send it to Scriptable once more.'
	};
	const tries = (left: number) =>
		`${codeTries - left} wrong ${codeTries - left === 1 ? 'try' : 'tries'}. ${left} left before the code locks.`;
	const spelled = (text: string) => text.split('-').map((group) => [...group].join(', ')).join(', dash, ');

	let heading = $state<HTMLElement>();
	let devicesHeading = $state<HTMLElement>();
	let notifyHeading = $state<HTMLElement>();
	let timerHeading = $state<HTMLElement>();
	let busy = $state(false);
	type Failure = { form: 'code' | 'remove' | 'notify' | 'timer'; id?: string; message: string };
	let failure = $state<Failure | null>(untrack(() => (form?.message ? { form: form.form, id: 'id' in form ? form.id : undefined, message: form.message } : null)));

	// ---- Waiting for the device ----

	/** Counts the owner's own changes, so an answer from before one is ignored. */
	let changes = 0;
	async function refresh() {
		const before = changes;
		try {
			const response = await fetch('/more/devices/status', { headers: { accept: 'application/json' } });
			if (!response.ok) return;
			const next = (await response.json()) as typeof data.answer;
			if (before !== changes || next.kind !== 'ready') return;
			follow(next.list);
			const inside = heading?.closest('section')?.contains(document.activeElement);
			latest = next;
			await tick();
			// A button the owner was on may be gone now.
			if (inside && document.activeElement === document.body) heading?.focus();
		} catch {
			// Offline or restarting: keep what's shown and try again.
		}
	}
	function follow(next: DeviceList) {
		if (tracked && next.pairing?.expiresAt === tracked.expiresAt)
			tracked.lastAttemptsLeft = next.pairing.attemptsLeft;
	}
	$effect(() => {
		if (!waiting) return;
		const second = setInterval(() => (now = Date.now() + ahead), 1000);
		const check = () => {
			if (document.visibilityState === 'visible') refresh();
		};
		const poll = setInterval(check, 3000);
		document.addEventListener('visibilitychange', check);
		return () => {
			clearInterval(second);
			clearInterval(poll);
			document.removeEventListener('visibilitychange', check);
		};
	});
	// A code that no longer works isn't kept. One that replaced it is followed instead.
	$effect(() => {
		if (code?.kind === 'replaced' && openUntil)
			tracked = { expiresAt: openUntil, code: null, lastAttemptsLeft: null, replaced: true };
		else if (tracked?.code && code && code.kind !== 'open') tracked.code = null;
	});

	// ---- The owner's presses ----

	const press =
		(where: Pick<Failure, 'form' | 'id'>, done: (result: Record<string, unknown>) => Promise<void>): SubmitFunction =>
		() => {
			busy = true;
			failure = null;
			return async ({ result }) => {
				changes++;
				busy = false;
				if (result.type === 'success') await done(result.data ?? {});
				else {
					const said = result.type === 'failure' ? result.data?.message : null;
					failure = { ...where, message: typeof said === 'string' ? said : "Couldn't reach the server. Try again." };
					await refreshQuietly('coach:devices');
				}
			};
		};

	const created = press({ form: 'code' }, async (result) => {
		const next = result.created as { code: string; expiresAt: string; now: number };
		tracked = { expiresAt: next.expiresAt, code: next.code, lastAttemptsLeft: null };
		if (answer.kind === 'ready')
			latest = {
				...answer,
				now: next.now,
				list: { ...answer.list, pairing: { expiresAt: next.expiresAt, attemptsLeft: codeTries } }
			};
		await tick();
		heading?.focus();
	});
	const cancelled = press({ form: 'code' }, async () => {
		await refreshQuietly('coach:devices');
		// The device may have used it just before.
		if (code?.kind !== 'paired') {
			tracked = null;
			showToast('Code cancelled.');
		}
		await tick();
		heading?.focus();
	});
	const removing = (device: Device) =>
		press({ form: 'remove', id: device.id }, async () => {
			if (code?.kind === 'paired' && code.device.id === device.id) tracked = null;
			await refreshQuietly('coach:devices');
			showToast(`Removed ${device.name}.`);
			await tick();
			devicesHeading?.focus();
		});

	const silencing = (id: string, name: string) =>
		press({ form: 'notify', id }, async () => {
			void turnedOff(id);
			await refreshQuietly('coach:devices');
			showToast(`Notifications are off on ${name}.`);
			await tick();
			notifyHeading?.focus();
		});

	const timing = (said: string) =>
		press({ form: 'timer' }, async () => {
			await refreshQuietly('coach:devices');
			showToast(said);
			await tick();
			timerHeading?.focus();
		});

	const spoken = $derived.by(() => {
		if (!hydrated || !code) return '';
		if (code.kind === 'open')
			return code.attemptsLeft < codeTries ? tries(code.attemptsLeft) : shown ? 'Pairing code created.' : '';
		if (code.kind === 'paired') return `${code.device.name} is paired.`;
		if (code.kind === 'expired') return 'The code expired.';
		if (code.kind === 'locked') return 'The code is locked after five wrong tries.';
		return 'The code stopped working.';
	});
</script>

<svelte:head><title>Devices · Settings</title></svelte:head>

{#snippet createButton(label: string, primary = true)}
	<form method="POST" action="?/create" use:enhance={created}>
		<button class={['pc-btn pc-btn--lg', primary && 'pc-btn--primary']} disabled={busy}>{label}</button>
	</form>
{/snippet}

{#snippet cancelButton()}
	<form method="POST" action="?/cancel" use:enhance={cancelled}>
		<button class="pc-btn pc-btn--lg" disabled={busy}>Cancel code</button>
	</form>
{/snippet}

{#snippet checkLink(expiresAt: string)}
	<noscript><a class="pc-btn pc-btn--lg" href="/more/devices?check={encodeURIComponent(expiresAt)}">Check if it paired</a></noscript>
{/snippet}

{#snippet connect()}
		<ol class="steps">
			<li>
				Get <a href="https://apps.apple.com/app/id6759689999" target="_blank" rel="noreferrer">PushWard</a> on your iPhone and
				sign in with Apple.
			</li>
			<li>In PushWard, open Settings › Integration Key and copy the key.</li>
			<li>Paste it here.</li>
		</ol>
		<form class="stack" method="POST" action="?/timerKey" use:enhance={timing('PushWard is connected.')}>
			<label class="pc-field">
				<span>Key</span>
				<input type="password" name="key" required autocomplete="off" autocapitalize="off" spellcheck="false" maxlength="200" placeholder="hlk_…" />
			</label>
			<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={busy}>Connect</button>
		</form>
{/snippet}

<div class="page narrow">
	<PageHeader title="Devices" back={{ href: '/more', label: 'Settings' }} />
	<p class="pc-sr" role="status">{spoken}</p>

	{#if !list}
		<section class="pc-empty" aria-labelledby="unreach-h">
			<h2 class="pc-empty__title" id="unreach-h">Can't load your devices</h2>
			<p class="pc-empty__body">Your coach server didn't answer. Paired devices stay paired.</p>
			<div class="pc-actions"><a class="pc-btn" href="/more/devices" data-sveltekit-reload>Try again</a></div>
		</section>
	{:else}
		{#if !list.canPair}
			<section class="pc-card stack" aria-labelledby="pair-h">
				<h2 class="pc-headline" id="pair-h">Pairing isn't set up</h2>
				<p class="pc-callout">
					Pairing needs a password that the coach server and this web app share, so nothing else can hand out access. To set it up:
				</p>
				<ol class="steps">
					<li>Make up a long, random value. A password manager can create one.</li>
					<li>Set it as <code>COACH_INTERNAL_TOKEN</code> for the coach server, and set the same value for the web app.</li>
					<li>Restart both. Restarting only one isn't enough.</li>
				</ol>
			</section>
		{:else}
			<section class="pc-card stack" aria-labelledby="pair-h">
				{#if waiting && openUntil}
					<div class="head">
						<h2 class="pc-headline" id="pair-h" tabindex="-1" bind:this={heading}>{shown ? 'Pairing code' : 'A code is still open'}</h2>
						{#if hydrated}<span class="pc-pill" role="timer">{timeLeft(openUntil, now)} left</span>{/if}
					</div>
					{#if shown}
						<p class="code" translate="no">
							<span class="pc-sr">{spelled(shown)}</span>
							<span class="groups" aria-hidden="true">
								{#each shown.split('-') as group, g (g)}
									<span class="chars">{#if g}<i class="dash">-</i>{/if}{#each group as char, i (i)}<b>{char}</b>{/each}</span>
								{/each}
							</span>
						</p>
						<p class="pc-callout">
							Type it on the device before {clockTime(openUntil)}. 0 and 1 are always numbers: codes never use the letters
							O, I, L or U.
						</p>
						<p class="pc-callout">
							This is the only time it's shown. If you reload or leave this page, you'll need a new code.
						</p>
					{:else}
						<p class="pc-callout">
							{code?.kind === 'replaced' || tracked?.replaced ? 'It was created in another window and replaced the one shown here. ' : ''}It works until
							{clockTime(openUntil)}, but a code is shown only once, so it can't come back. If you don't have it, create a
							new one. That replaces it.
						</p>
					{/if}
					{#if list.pairing && list.pairing.attemptsLeft < codeTries}
						<p class="pc-error">{tries(list.pairing.attemptsLeft)}</p>
					{/if}
					{#if !shown}{@render createButton('Create a new code')}{/if}
					{@render checkLink(openUntil)}
					{@render cancelButton()}
				{:else if code?.kind === 'paired'}
					<div class="head">
						<span class="ok"><Check size={18} strokeWidth={2.5} aria-hidden="true" /></span>
						<h2 class="pc-headline" id="pair-h" tabindex="-1" bind:this={heading}>{code.device.name} is paired</h2>
					</div>
					<p class="pc-callout">Its code is used up. Pairing another device needs a new one.</p>
					{@render createButton('Pair another device', false)}
				{:else if code}
					<h2 class="pc-headline" id="pair-h" tabindex="-1" bind:this={heading}>
						{code.kind === 'expired' ? 'The code expired' : code.kind === 'locked' ? 'The code is locked' : 'The code stopped working'}
					</h2>
					<p class="pc-callout">
						{#if code.kind === 'expired'}
							Codes last 10 minutes, and no device used this one in time.
						{:else if code.kind === 'locked'}
							It was entered wrong five times, so it no longer works. If you didn't enter it, someone else who can reach your coach did.
						{:else}
							Five wrong tries lock a code, and cancelling it in another window ends it too. No device was paired with it.
						{/if}
					</p>
					{@render createButton('Create a new code')}
				{:else}
					<h2 class="pc-headline" id="pair-h" tabindex="-1" bind:this={heading}>Pair a device</h2>
					<p class="pc-callout">
						Create a code here, then type it into the app on your iPhone, Watch or Windows PC. It works for one device and lasts 10
						minutes.
					</p>
					{@render createButton('Create pairing code')}
				{/if}
				{#if failure?.form === 'code'}<p class="pc-error" role="alert">{failure.message}</p>{/if}
			</section>
		{/if}

		<section aria-labelledby="devices-h">
			<div class="pc-sh">
				<h2 class="pc-sh__title" id="devices-h" tabindex="-1" bind:this={devicesHeading}>Paired devices</h2>
				{#if list.devices.length}<span class="pc-sh__meta">{list.devices.length}</span>{/if}
			</div>
			{#if list.devices.length}
				<ul class="pc-card is-flush pc-list">
					{#each list.devices as device (device.id)}
						{@const Icon = icons[device.platform]}
						<li class="device">
							<div class="pc-row">
								<span class="pc-row__lead"><Icon size={20} aria-hidden="true" /></span>
								<span class="pc-row__body">
									<span class="pc-row__title">{device.name}</span>
									<span class="pc-row__sub">{platformLabel[device.platform]}</span>
									<span class="pc-row__meta">{pairedOn(device)}</span>
									<span class="pc-row__meta">{lastUsed(device, now)}</span>
								</span>
							</div>
							<details {...unfolded(failure?.form === 'remove' && failure.id === device.id)}>
								<summary class="pc-btn pc-btn--sm">
									<span class="closed">Remove…</span><span class="opened">Keep</span><span class="pc-sr"> {device.name}</span>
								</summary>
								<form class="stack" method="POST" action="?/remove" use:enhance={removing(device)}>
									<input type="hidden" name="id" value={device.id} />
									<p class="pc-callout">
										Its next request to your coach is refused. This can't be undone:
										{afterwards[device.platform]}
									</p>
									{#if failure?.form === 'remove' && failure.id === device.id}<p class="pc-error" role="alert">{failure.message}</p>{/if}
									<button class="pc-btn pc-btn--accent" disabled={busy}>Remove this device</button>
								</form>
							</details>
						</li>
					{/each}
				</ul>
			{:else}
				<div class="pc-empty">
					<span class="pc-empty__icon"><MonitorSmartphone size={24} aria-hidden="true" /></span>
					<h3 class="pc-empty__title">No devices paired</h3>
					<p class="pc-empty__body">The iPhone, Watch and Windows apps aren't ready yet. Once you have one, it shows here after you pair it.</p>
				</div>
			{/if}
		</section>
	{/if}

	{#if data.timer}
		{@const timer = data.timer.now}
		<section aria-labelledby="live-timer">
			<div class="pc-sh"><h2 class="pc-sh__title" id="live-timer" tabindex="-1" bind:this={timerHeading}>Live timer on your lock screen</h2></div>
			<div class="pc-card stack">
				{#if timer}
					{@const note = timerNote(timer)}
					<div class="head">
						<Timer size={20} aria-hidden="true" />
						<b>PushWard</b>
						<span class="pc-pill">{!timer.on ? 'Off' : timer.problem === 'refused' ? 'Stopped' : 'On'}</span>
					</div>
					<p class="pc-callout">
						{timer.lastSentAt ? `Last updated ${dayTime(timer.lastSentAt)}.` : 'Nothing sent yet.'}
						{#if timer.limit !== null && !note}{timer.used} of {timer.limit} free updates used this month.{/if}
						It isn't updated while your PC is off or offline.
					</p>
					{#if note}<p class="pc-callout"><b>{note}</b></p>{/if}
					<form method="POST" action="?/timerOn" use:enhance={timing(timer.on ? 'The live timer is off.' : 'The live timer is on.')}>
						<input type="hidden" name="on" value={String(!timer.on)} />
						<button class="pc-btn" disabled={busy}>{timer.on ? 'Turn off' : 'Turn on'}</button>
					</form>
				{:else}
					<p class="pc-callout">
						Counts your rest on the lock screen and in the Dynamic Island. Coach can't do that by itself, so the free app
						PushWard shows it. PushWard sees the names of your exercises and the times, never weights, reps, health or food.
					</p>
				{/if}
				{#if timer}
					<details class="connect" {...unfolded(timer.problem === 'refused' || failure?.form === 'timer')}>
						<summary>Use another key or remove it <ChevronDown size={18} aria-hidden="true" /></summary>
						<div class="stack">
							{@render connect()}
							<form method="POST" action="?/timerOff" use:enhance={timing('PushWard is removed.')}>
								<button class="pc-btn" disabled={busy}>Remove PushWard</button>
							</form>
						</div>
					</details>
				{:else}
					{@render connect()}
				{/if}
				{#if failure?.form === 'timer'}<p class="pc-error" role="alert">{failure.message}</p>{/if}
			</div>
			<p class="pc-section-note">You get the live timer or notifications, not both. Turning one on turns the other off.</p>
		</section>
	{/if}

	{#if data.notified}
		<section aria-labelledby="notify-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="notify-h" tabindex="-1" bind:this={notifyHeading}>Workout notifications</h2></div>
			{#if data.notified.length}
				<ul class="pc-card is-flush pc-list">
					{#each data.notified as { id, name, addedAt, lastSentAt } (id)}
						<li>
							<form class="pc-row" method="POST" action="?/notifyOff" use:enhance={silencing(id, name)}>
								<input type="hidden" name="id" value={id} />
								<span class="pc-row__lead"><Bell size={20} aria-hidden="true" /></span>
								<span class="pc-row__body">
									<span class="pc-row__title">{name}</span>
									<span class="pc-row__meta">On since {fullDate(addedAt)}</span>
									<span class="pc-row__meta">{lastSentAt ? `Last sent ${dayTime(lastSentAt)}` : 'None sent yet'}</span>
									{#if failure?.form === 'notify' && failure.id === id}<span class="pc-error" role="alert">{failure.message}</span>{/if}
								</span>
								<button class="pc-btn pc-btn--sm" disabled={busy}>Turn off<span class="pc-sr"> for {name}</span></button>
							</form>
						</li>
					{/each}
				</ul>
				<p class="pc-section-note">None come while your PC is off or offline.</p>
			{:else}
				<p class="pc-callout">Off on every device. Choose them at the end of the workout screen, on the device that should get them.</p>
			{/if}
		</section>
	{/if}
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.stack {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	h2:focus {
		outline: none;
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 22px;
	}
	.head h2 {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.head .pc-pill {
		margin-left: auto;
	}
	.ok {
		display: grid;
		place-items: center;
		flex: none;
		width: 28px;
		height: 28px;
		border-radius: var(--radius-full);
		background: var(--positive-tint);
		color: var(--positive);
	}
	.steps {
		display: grid;
		gap: var(--space-2);
		padding-left: var(--space-5);
		list-style: decimal;
		font-size: 14px;
		line-height: 20px;
	}
	code {
		font-size: 0.95em;
		font-weight: 600;
		overflow-wrap: anywhere;
	}

	.connect summary {
		display: flex;
		align-items: center;
		min-height: var(--tap);
		gap: var(--space-1);
		font-weight: 600;
		cursor: pointer;
		list-style: none;
	}
	.connect summary::-webkit-details-marker {
		display: none;
	}
	.connect[open] summary > :global(svg) {
		transform: rotate(180deg);
	}
	.steps a {
		text-decoration: underline;
	}

	/* The code: two groups of five, on one line when there's room and never split inside a group. */
	.code .pc-sr {
		user-select: none;
	}
	.groups {
		display: flex;
		flex-wrap: wrap;
		justify-content: center;
		gap: var(--space-2);
		padding-block: var(--space-2);
	}
	.chars {
		position: relative;
		display: flex;
		gap: 4px;
	}
	.chars b {
		display: grid;
		place-items: center;
		width: 44px;
		height: 60px;
		border-radius: var(--radius-sm);
		background: var(--surface-2);
		font-size: 34px;
		line-height: 1;
		font-weight: 700;
		font-variant-numeric: tabular-nums;
	}
	.dash {
		display: none;
		align-items: center;
		padding-inline: var(--space-1);
		color: var(--ink-3);
		font-size: 28px;
		font-style: normal;
	}
	@media (min-width: 40rem) {
		.groups {
			flex-wrap: nowrap;
			gap: var(--space-1);
		}
		.dash {
			display: flex;
		}
	}

	/* "Remove…" sits at the row's end; the question opens under the row without moving it. */
	.device {
		position: relative;
	}
	.device .pc-row {
		align-items: flex-start;
		padding-right: 116px;
	}
	.device summary {
		position: absolute;
		top: var(--space-3);
		right: var(--space-4);
		list-style: none;
	}
	.device summary::-webkit-details-marker {
		display: none;
	}
	.device details[open] .closed,
	.device details:not([open]) .opened {
		display: none;
	}
	.device form {
		padding: 0 var(--space-4) var(--space-4);
	}
</style>
