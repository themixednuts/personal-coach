<script lang="ts">
	/**
	 * "Tell the coach" (owner, Dec 10): one field, typed or spoken, no kinds. It opens `/tell`,
	 * which checks the text and suggests an action; nothing is saved until the owner confirms. A plain GET form, so it works
	 * without JavaScript; the mic only fills the field.
	 */
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import MicButton from '#lib/voice/MicButton.svelte';

	/** `titled`: the screen already says "Tell the coach" above. */
	let { value = '', id = 'tell-text', titled = false }: { value?: string; id?: string; titled?: boolean } = $props();
	let text = $state('');
	$effect.pre(() => {
		text = value;
	});
</script>

<form class="tell" method="GET" action="/tell">
	<label class={titled ? 'pc-sr' : 'pc-caption'} for={id}>Tell the coach</label>
	<div class="row">
		<div class="pc-field">
			<input
				{id}
				name="text"
				bind:value={text}
				autocomplete="off"
				maxlength="500"
				placeholder="weighed 182.4"
				aria-describedby="{id}-examples"
				enterkeyhint="go"
			/>
		</div>
		<MicButton
			describedBy="{id}-voice"
			onTranscript={(heard, parse) => {
				// The transcript lands in the field, editable, and its reading shows on /tell. Nothing
				// is saved until the owner confirms a proposal there.
				text = heard;
				const href = `/tell?text=${encodeURIComponent(heard)}`;
				if (parse && page.url.pathname === '/tell') void goto(href, { shallow: true, state: { tell: { text: heard, outcome: parse } } });
				else void goto(href);
				document.getElementById(id)?.focus();
			}}
		/>
		<button class="pc-btn pc-btn--primary">Check</button>
	</div>
	<p class="pc-footnote" id="{id}-examples">Also "pushups 12" or "+2 limes". You check it before anything is saved.</p>
</form>

<style>
	.tell {
		display: grid;
		gap: var(--space-2);
	}
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto auto;
		align-items: center;
		gap: var(--space-2);
	}
	.pc-field {
		min-width: 0;
	}
	.row > .pc-btn {
		order: 2;
	}
	.row :global(.voice-hint) {
		order: 3;
	}
	@media (max-width: 22rem) {
		.row {
			grid-template-columns: minmax(0, 1fr) auto;
		}
		.row > .pc-btn {
			grid-column: 1 / -1;
		}
	}
</style>
