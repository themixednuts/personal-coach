<script lang="ts">
	/**
	 * Settings > Apple Health: what the iPhone's Shortcuts app last sent and when, and the steps to
	 * set it up by hand. iOS only installs a ready-made shortcut that was signed on a Mac.
	 *
	 * The labels are the ones iOS 26 shows. The steps ask for as little typing as they can: the
	 * field names, and three things to paste.
	 */
	import { ChevronRight, Dumbbell, KeyRound, Scale } from '@lucide/svelte';
	import { lastUsed } from '#lib/devices.js';
	import { latestProblem, type Received } from '#lib/health.js';
	import { ago } from '#lib/money/labels.js';
	import CopyText from '#lib/ui/CopyText.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();

	const kinds = [
		{ kind: 'weight', name: 'Weight', one: 'weight', many: 'weights', where: '/train/body', icon: Scale },
		{ kind: 'workout', name: 'Workouts', one: 'workout', many: 'workouts', where: '/train/history', icon: Dumbbell }
	] as const;
	const receipt = (kind: Received['kind']) => data.received?.find((r) => r.kind === kind) ?? null;
	const when = (iso: string) =>
		new Intl.DateTimeFormat('en-US', { weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' }).format(new Date(iso));

	// The browser's own address is the one the phone can reach; behind a proxy the server's may not be.
	let origin = $state<string | null>(null);
	$effect(() => {
		origin = location.origin;
	});
	const address = $derived(`${origin ?? data.origin}/v1/health/import`);
	const reachable = $derived(/^https:\/\/(?!localhost|127\.|\[)/.test(address));
	const weightFields = [
		['type', 'Type the word Weight'],
		['value', 'Health Samples, then Value'],
		['unit', 'Health Samples, then Unit'],
		['start', 'Health Samples, then Start Date. Date Format: ISO 8601. Turn on Include ISO 8601 Time'],
		['source', 'Health Samples, then Source']
	] as const;
	const workoutFields = [
		['type', 'Type the word Workout'],
		['id', 'Repeat Item, then Identifier'],
		['activity', 'Repeat Item, then Workout Type'],
		['start', 'Repeat Item, then Start Date. Date Format: ISO 8601. Turn on Include ISO 8601 Time'],
		['end', 'Repeat Item, then End Date, with the same date format'],
		['kcal', 'Choose Number instead of Text. Repeat Item, then Active Calories'],
		['bpm', 'Repeat Item, then Average Heart Rate'],
		['distance', 'Repeat Item, then Total Distance'],
		['source', 'Repeat Item, then Source Name']
	] as const;
</script>

<svelte:head><title>Apple Health · Settings</title></svelte:head>

{#snippet fields(rows: readonly (readonly [string, string])[])}
	<dl class="fields">
		{#each rows as [name, value] (name)}
			<div><dt><code translate="no">{name}</code></dt><dd>{value}</dd></div>
		{/each}
	</dl>
{/snippet}

<div class="page narrow">
	<PageHeader title="Apple Health" back={{ href: '/more', label: 'Settings' }} />

	<section aria-labelledby="arrived-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="arrived-h">What arrived</h2></div>
		{#if data.received}
			<ul class="pc-card is-flush pc-list">
				{#each kinds as { kind, name, one, many, where, icon: Icon } (kind)}
					{@const last = receipt(kind)}
					{@const problem = last && latestProblem(last)}
					<li>
						<a class="pc-row top" href={where}>
							<span class="pc-row__lead"><Icon size={20} aria-hidden="true" /></span>
							<span class="pc-row__body">
								<span class="pc-row__title">{name}</span>
								{#if last}
									<span class="pc-row__sub">Last received {ago(last.receivedAt, data.now)}, {when(last.receivedAt)}</span>
									<span class="pc-row__meta">Through {last.sender ?? 'this web app'}{problem ? '' : `: ${last.answer}`}</span>
									<span class="pc-row__meta">
										{last.kept
											? `${last.kept} ${last.kept === 1 ? one : many} here from Apple Health${last.newestAt ? `, newest ${when(last.newestAt)}` : ''}`
											: `No ${many} here from Apple Health`}
									</span>
									{#if problem}<span class="warn">Last run: {problem}</span>{/if}
								{:else}
									<span class="pc-row__sub">Nothing received yet</span>
								{/if}
							</span>
							<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
						</a>
					</li>
				{/each}
			</ul>
		{:else}
			<div class="pc-card">
				<p class="pc-callout">Your coach server didn't answer, so what arrived is unknown. <a href="/more/health" data-sveltekit-reload>Try again</a></p>
			</div>
		{/if}
		<p class="pc-section-note">
			This comes through the Shortcuts app on your iPhone, and only when a shortcut runs. Apple Health can have newer data that hasn't been
			sent. Nothing is sent back to Apple Health.
		</p>
	</section>

	<section aria-labelledby="key-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="key-h">Key</h2></div>
		<div class="pc-card is-flush">
			<a class="pc-row" href="/more/devices#shortcuts">
				<span class="pc-row__lead"><KeyRound size={20} aria-hidden="true" /></span>
				<span class="pc-row__body">
					{#if !data.keys}
						<span class="pc-row__title">Couldn't check</span>
					{:else if data.keys.length}
						<span class="pc-row__title">{data.keys.length === 1 ? 'One key' : `${data.keys.length} keys`}</span>
						{#each data.keys as key (key.id)}<span class="pc-row__sub">{lastUsed(key, data.now)}</span>{/each}
					{:else}
						<span class="pc-row__title">No key yet</span>
						<span class="pc-row__sub">You create one during the steps below</span>
					{/if}
				</span>
				<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
			</a>
		</div>
	</section>

	<section aria-labelledby="setup-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="setup-h">Set it up on your iPhone</h2></div>
		<div class="pc-card stack">
			<p class="pc-callout">
				Open this page on the iPhone, with Tailscale on, so you can copy from it. You build the shortcut once, by hand. The names below are
				the ones iOS 26 uses; a newer iOS may word some differently.
			</p>

			<details id="weight" open={!receipt('weight')}>
				<summary><span class="pc-headline">1. Weight</span></summary>
				<ol class="steps">
					<li>Open <b>Shortcuts</b>, tap <b>+</b> and name it <b>Send weight</b>.</li>
					<li>
						Add the action <b>Find Health Samples</b>. Set Type to <b>Weight</b>, Sort by to <b>Start Date</b>, Order to
						<b>Latest First</b>, and turn on <b>Limit</b> with <b>5</b>.
					</li>
					<li>
						Add the action <b>Get Contents of URL</b> and paste this address as the URL:
						{#if reachable}
							<CopyText label="address" text={address} />
						{:else}
							<span class="note">Open this page on your iPhone to see the address. The one this browser uses ({address}) only works on this computer.</span>
						{/if}
					</li>
					<li>
						Open that action's details with its arrow. Set Method to <b>POST</b>. Under Headers, add one. Its key is:
						<CopyText label="header name" text="Authorization" />
						For its value, <a href="/more/devices#shortcuts">create a Shortcuts key</a> and paste it.
					</li>
					<li>
						Set Request Body to <b>JSON</b> and add these as Text fields. To fill one, tap it and pick <b>Health Samples</b> above the
						keyboard. Then tap that word in the field to choose the part you need.
						{@render fields(weightFields)}
					</li>
					<li>Add the action <b>Show Notification</b> and put <b>Contents of URL</b> in it.</li>
					<li>
						Run it with the play button. Allow access to weight, and choose <b>Always Allow</b> when it asks to send. You should see
						something like “5 weights added.”
					</li>
				</ol>
			</details>

			<details id="workouts">
				<summary><span class="pc-headline">2. Workouts (needs one more app)</span></summary>
				<p class="pc-callout">
					Shortcuts can't read workouts by itself. <b>Actions</b>, a free app by Sindre Sorhus, adds that. Its App Store page says it collects no
					data linked to you. Skip this part if you'd rather not install it: weight works without it.
				</p>
				<ol class="steps">
					<li>Install <b>Actions</b> from the App Store and open it once.</li>
					<li>Make a new shortcut named <b>Send workouts</b>.</li>
					<li>Add <b>Find Workout</b> from Actions. Sort by <b>Start Date</b>, <b>Latest First</b>, with a limit of <b>5</b>.</li>
					<li>Add <b>Repeat with Each</b>, and put the next two actions inside it.</li>
					<li>
						Add <b>Get Contents of URL</b> with the same address, method and header as before. You can copy the header's value from
						Send weight. Set Request Body to <b>JSON</b> with these fields:
						{@render fields(workoutFields)}
					</li>
					<li>Add <b>Show Notification</b> with <b>Contents of URL</b>.</li>
					<li>Run it once and allow everything it asks for.</li>
				</ol>
			</details>

			<details id="automatic">
				<summary><span class="pc-headline">3. Run it on its own</span></summary>
				<p class="pc-callout">
					A locked iPhone doesn't let Shortcuts read Apple Health. So use a moment when it's unlocked, such as closing an app you use
					every day. A set time of day often fails.
				</p>
				<ol class="steps">
					<li>In Shortcuts, open <b>Automation</b> and tap <b>+</b>.</li>
					<li>Choose <b>App</b>, pick your scale's app or one you use daily, and choose <b>Is Closed</b>.</li>
					<li>Choose <b>Run Immediately</b>, then pick <b>Send weight</b>.</li>
					<li>Do the same for <b>Send workouts</b>.</li>
				</ol>
				<p class="pc-callout">Sending the same data again changes nothing, so it can run as often as you like.</p>
			</details>

			<details id="trouble">
				<summary><span class="pc-headline">If something goes wrong</span></summary>
				<dl class="trouble">
					<div>
						<dt>“The request timed out” or it can't connect</dt>
						<dd>Check that Tailscale is on, and that the PC running Personal Coach is awake.</dd>
					</div>
					<div>
						<dt>“No Samples Found”</dt>
						<dd>
							Apple Health has no weight, or Shortcuts may not read it. In the Health app, tap your picture, then Apps, then Shortcuts, and turn on
							Weight.
						</dd>
					</div>
					<div>
						<dt>“This action is trying to share Health items, which is not allowed”</dt>
						<dd>
							Lower the limit. To send many older ones at once, turn on Settings, Apps, Shortcuts, Advanced, Allow Sharing Large Amounts of Data
							first.
						</dd>
					</div>
					<div>
						<dt>“Personal Coach doesn't know this key”</dt>
						<dd>
							The key was removed or not pasted whole. <a href="/more/devices#shortcuts">Create a new one</a> and paste it in, with the word Bearer.
						</dd>
					</div>
					<div>
						<dt>Some were refused</dt>
						<dd>The message says which and why. It's usually the date format. The others are saved.</dd>
					</div>
				</dl>
			</details>
		</div>
	</section>

	<section aria-labelledby="know-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="know-h">Good to know</h2></div>
		<ul class="pc-card know">
			<li>A weight or workout you remove here stays removed, even when it's sent again. Apple Health keeps its own copy.</li>
			<li>Deleting something in Apple Health doesn't remove it here.</li>
			<li>A workout you also logged in Train shows with that session and counts once.</li>
		</ul>
	</section>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	section + section {
		margin-top: var(--space-6);
	}
	.stack {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.top {
		align-items: flex-start;
	}
	.warn {
		display: block;
		margin-top: var(--space-1);
		color: var(--danger);
		font-size: 13px;
		line-height: 18px;
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	details {
		padding-top: var(--space-3);
		border-top: 1px solid var(--hairline);
	}
	summary {
		min-height: var(--tap);
		align-content: center;
		cursor: pointer;
	}
	summary .pc-headline {
		margin-left: var(--space-1);
	}
	details > :global(* + *) {
		margin-top: var(--space-3);
	}
	.steps {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
		padding-left: var(--space-5);
		list-style: decimal;
		font-size: 15px;
		line-height: 22px;
	}
	.steps :global(.copy) {
		margin-block: var(--space-2);
	}
	.note {
		display: block;
		margin-top: var(--space-1);
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
		overflow-wrap: anywhere;
	}
	.fields,
	.trouble {
		display: grid;
		gap: var(--space-2);
		margin: var(--space-2) 0 0;
	}
	.fields div {
		display: grid;
		grid-template-columns: 5.25rem minmax(0, 1fr);
		gap: var(--space-2);
	}
	.fields code {
		font-weight: 700;
	}
	.fields dd,
	.trouble dd {
		margin: 0;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	.trouble {
		gap: var(--space-3);
	}
	.trouble dt {
		font-size: 14px;
		line-height: 20px;
		font-weight: 600;
	}
	.know {
		display: grid;
		gap: var(--space-2);
		padding-left: calc(var(--space-4) + var(--space-5));
		list-style: disc;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
</style>
