import { expect, test } from 'vite-plus/test';

/**
 * The shell refreshes the page every minute. These ways of writing it would take away what someone
 * is typing, or close what they have open, and each looks right until a minute has passed.
 */
const files = import.meta.glob<string>(['/src/**/*.{svelte,ts}', '!/src/**/*.test.ts'], {
	query: '?raw',
	import: 'default',
	eager: true
});
const sources = Object.entries(files).map(([name, text]) => ({ name, text }));
const found = (pattern: RegExp, but: (match: string, name: string) => boolean = () => false) =>
	sources.flatMap(({ name, text }) =>
		[...text.matchAll(pattern)]
			.filter(([match]) => !but(match, name))
			.map(([match]) => `${name}: ${match.replace(/\s+/g, ' ')}`)
	);

test('a field starts from defaultValue or defaultChecked, unless script follows what is typed', () => {
	// Svelte writes `value={...}` over the text at the first refresh after a page load.
	const fields = found(
		/<(?:input|textarea)\b(?:[^<>]|=>)*?\s(?:value|checked)=\{(?:[^<>]|=>)*?>/g,
		(field) =>
			/type="hidden"/.test(field) ||
			/\son(?:input|change)=|\{on(?:input|change)\}/.test(field) ||
			/\sbind:(?:value|checked|group)=/.test(field) ||
			// The value of a choice is what it stands for.
			(/type=(?:"(?:radio|checkbox)"|\{multiple)/.test(field) && !/\schecked=\{/.test(field))
	);
	expect(fields).toEqual([]);
});

test('a fold is `unfolded(...)` or bound, so it stays as the reader left it', () => {
	expect(found(/<details\b[^>]*?\sopen=\{/g)).toEqual([]);
});

test('refreshes keep the open sheet and wait for an answer', () => {
	expect(
		found(
			/\b(?:invalidateAll|invalidate|pushState|replaceState)\(/g,
			(_, name) => name === '/src/lib/ui/connection.svelte.ts'
		)
	).toEqual([]);
});

test('days and times come from dates.ts, which knows the time zone they belong to', () => {
	// Another formatter would use the browser's zone, and change the page's days once it is live.
	expect(
		found(
			/new Intl\.DateTimeFormat\([^;]*?\)\.|new Intl\.DateTimeFormat\([^;]*;|\.toLocale(?:Date|Time)String\(|\.toDateString\(/g,
			(match, name) =>
				name === '/src/lib/dates.ts' ||
				name.startsWith('/src/lib/server/') ||
				match.includes("timeZone: 'UTC'")
		)
	).toEqual([]);
});
