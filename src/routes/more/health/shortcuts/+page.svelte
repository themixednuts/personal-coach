<script lang="ts">
	/**
	 * Settings > Apple Health > Shortcuts: the steps to send it with Apple's Shortcuts app, for whoever
	 * would rather not install another. iOS only installs a ready-made shortcut that was signed on a
	 * Mac, so it is built by hand.
	 *
	 * The labels are the ones iOS 26 shows. The steps ask for as little typing as they can: the
	 * field names, and three things to paste.
	 */
	import ImportAddress from '#lib/health/ImportAddress.svelte';
	import CopyText from '#lib/ui/CopyText.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();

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

<svelte:head><title>Shortcuts · Apple Health</title></svelte:head>

{#snippet fields(rows: readonly (readonly [string, string])[])}
	<dl class="fields">
		{#each rows as [name, value] (name)}
			<div><dt><code translate="no">{name}</code></dt><dd>{value}</dd></div>
		{/each}
	</dl>
{/snippet}

<div class="page narrow">
	<PageHeader title="Shortcuts" back={{ href: '/more/health', label: 'Apple Health' }} />

	<section aria-labelledby="setup-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="setup-h">Set it up on your iPhone</h2></div>
		<div class="pc-card stack">
			<p class="pc-callout">
				This sends weight without another app, but takes longer to set up than <a href="/more/health">the free app</a>. Open this page on the
				iPhone, with Tailscale on, so you can copy from it. You build the shortcut once, by hand. The names below are
				the ones iOS 26 uses; a newer iOS may word some differently.
			</p>

			<details id="weight" open>
				<summary><span class="pc-headline">1. Weight</span></summary>
				<ol class="steps">
					<li>Open <b>Shortcuts</b>, tap <b>+</b> and name it <b>Send weight</b>.</li>
					<li>
						Add the action <b>Find Health Samples</b>. Set Type to <b>Weight</b>, Sort by to <b>Start Date</b>, Order to
						<b>Latest First</b>, and turn on <b>Limit</b> with <b>5</b>.
					</li>
					<li>
						Add the action <b>Get Contents of URL</b> and paste this address as the URL:
						<ImportAddress served={data.origin} />
					</li>
					<li>
						Open that action's details with its arrow. Set Method to <b>POST</b>. Under Headers, add one. Its key is:
						<CopyText label="header name" text="Authorization" />
						For its value, <a href="/more/health#key">create a key</a> and paste it.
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
				<p class="pc-callout">
					Sending the same data again changes nothing, so it can run as often as you like. Deleting something in Apple Health doesn't remove it
					here this way.
				</p>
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
							The key was removed or not pasted whole. <a href="/more/health#key">Create a new one</a> and paste it in, with the word Bearer.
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
</style>
