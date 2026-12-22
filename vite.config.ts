import adapter from '@sveltejs/adapter-node';
import { sveltekit } from '@sveltejs/kit/vite';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite-plus';
import { configDefaults } from 'vite-plus/test/config';

// Other checkouts of this repository live here; they check themselves.
const worktrees = ['.claude/worktrees/**', '.opencode/worktrees/**'];

export default defineConfig({
	plugins: [sveltekit({ adapter: adapter(), preprocess: vitePreprocess() })],
	test: { exclude: [...configDefaults.exclude, ...worktrees] },
	lint: {
		ignorePatterns: worktrees,
		overrides: [
			{
				// E-4: server code reaches coach-server only through `CoachApi` (Effect HttpClient:
				// timeouts, retries, typed errors, contracts). No raw fetch, global or `event.fetch`.
				files: [
					'src/lib/server/**/*.ts',
					'src/routes/**/+page.server.ts',
					'src/routes/**/+layout.server.ts',
					'src/routes/**/+server.ts',
					'src/hooks.server.ts'
				],
				rules: {
					'no-restricted-globals': [
						'error',
						{
							name: 'fetch',
							message: 'Call coach-server through CoachApi (#lib/server/effect/http).'
						}
					],
					'no-restricted-properties': [
						'error',
						{
							property: 'fetch',
							message: 'Call coach-server through CoachApi (#lib/server/effect/http).'
						}
					]
				}
			},
			{
				// The one boundary that binds SvelteKit's `event.fetch` into CoachApi's HttpClient.
				files: ['src/lib/server/effect/sveltekit.ts'],
				rules: { 'no-restricted-globals': 'off', 'no-restricted-properties': 'off' }
			}
		]
	},
	fmt: {
		useTabs: true,
		singleQuote: true,
		trailingComma: 'none',
		ignorePatterns: [...worktrees, 'crates/**', 'coach-apple/**', 'contracts/**']
	}
});
