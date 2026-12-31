import adapter from '@sveltejs/adapter-node';
import { sveltekit } from '@sveltejs/kit/vite';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite-plus';
import { configDefaults } from 'vite-plus/test/config';

// Other checkouts of this repository live here; they check themselves.
const worktrees = ['.claude/worktrees/**', '.opencode/worktrees/**'];

export default defineConfig({
	plugins: [
		sveltekit({
			adapter: adapter(),
			preprocess: vitePreprocess(),
			// Only for notifications, so only once they are turned on (`notify.svelte.ts`).
			serviceWorker: { register: false }
		})
	],
	// Builds and other checkouts change constantly, and none of it is part of this app.
	server: { watch: { ignored: ['**/target/**', '**/.coach-data/**', '**/.*/worktrees/**'] } },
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
