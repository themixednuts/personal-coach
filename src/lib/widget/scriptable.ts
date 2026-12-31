/**
 * Enough of Scriptable's API to run the widget script outside an iPhone, for tests: it keeps what the
 * script draws as a tree, and stands in for the Keychain, the files and the network. Only what
 * https://scriptable.app/docs/reference names is here, so a call to anything else fails.
 */

export type Colour = { light: string; dark: string };
export type Style = {
	size?: { width: number; height: number };
	spacing?: number;
	padding?: [number, number, number, number];
	background?: Colour;
	cornerRadius?: number;
	vertical?: boolean;
	align?: 'top' | 'center' | 'bottom';
	url?: string;
};
export type Drawn =
	| ({ kind: 'stack'; children: Drawn[] } & Style)
	| {
			kind: 'text';
			text: string;
			font: { weight: string; size: number };
			color?: Colour;
			lines: number;
			shrink: number;
			opacity: number;
	  }
	| { kind: 'image'; symbol: string; size: number; color?: Colour }
	| { kind: 'spacer'; length: number | null };

export type Answer = { status: number; body: string } | 'unreachable';

/** What stays on the phone between two runs. */
export class Phone {
	keychain = new Map<string, string>();
	files = new Map<string, string>();
	asked: { url: string; headers: Record<string, string> }[] = [];
	/** Set by what runs in Scriptable itself. */
	presented = false;
	readonly script = '/icloud/Coach.js';

	answer: (key: string) => Answer;

	constructor(source: string, answer: (key: string) => Answer) {
		this.answer = answer;
		this.files.set(this.script, source);
	}

	/** Runs the script as a widget of this size, or in the app without one. */
	async run(family: string | null, at: string, width = 402) {
		const { keychain, files: disk, asked, script } = this;
		const reply = (key: string) => this.answer(key);
		const present = () => void (this.presented = true);
		const clock = Date.parse(at);
		this.presented = false;

		class Clock extends Date {
			constructor(...given: unknown[]) {
				if (given.length) super(...(given as [number]));
				else super(clock);
			}
			static now() {
				return clock;
			}
		}
		class Size {
			width: number;
			height: number;
			constructor(width: number, height: number) {
				this.width = width;
				this.height = height;
			}
		}
		class Color implements Colour {
			light: string;
			dark: string;
			constructor(hex: string) {
				this.light = this.dark = hex;
			}
			static dynamic(light: Color, dark: Color) {
				return Object.assign(new Color(light.light), { dark: dark.dark });
			}
		}
		const strict = <T extends object>(target: T, name: string): T =>
			new Proxy(target, {
				get(it, key) {
					// wait looks for `then` on whatever it gets.
					if (typeof key === 'string' && key !== 'then' && !(key in it))
						throw new Error(`${name}.${key} isn't in Scriptable`);
					return Reflect.get(it, key);
				},
				set(it, key, value) {
					if (!(key in it)) throw new Error(`${name}.${String(key)} isn't in Scriptable`);
					return Reflect.set(it, key, value);
				}
			});

		const container = (node: Extract<Drawn, { kind: 'stack' }>) => ({
			addText(text: string) {
				if (typeof text !== 'string') throw new Error('addText wants a string');
				const drawn: Extract<Drawn, { kind: 'text' }> = {
					kind: 'text',
					text,
					font: { weight: 'regular', size: 16 },
					lines: 0,
					shrink: 1,
					opacity: 1
				};
				node.children.push(drawn);
				return strict(
					{
						set font(font: { weight: string; size: number }) {
							drawn.font = font;
						},
						set textColor(color: Colour) {
							drawn.color = color;
						},
						set lineLimit(lines: number) {
							drawn.lines = lines;
						},
						set minimumScaleFactor(shrink: number) {
							drawn.shrink = shrink;
						},
						set textOpacity(opacity: number) {
							drawn.opacity = opacity;
						}
					},
					'WidgetText'
				);
			},
			addImage(image: { symbol: string }) {
				const drawn: Extract<Drawn, { kind: 'image' }> = {
					kind: 'image',
					symbol: image.symbol,
					size: 16
				};
				node.children.push(drawn);
				return strict(
					{
						set imageSize(size: Size) {
							drawn.size = size.width;
						},
						set tintColor(color: Colour) {
							drawn.color = color;
						}
					},
					'WidgetImage'
				);
			},
			addSpacer(length: number | null) {
				if (length === undefined) throw new Error('addSpacer wants a length or null');
				node.children.push({ kind: 'spacer', length });
			},
			addStack() {
				const child: Extract<Drawn, { kind: 'stack' }> = {
					kind: 'stack',
					children: [],
					align: 'top'
				};
				node.children.push(child);
				return strict(
					{
						...container(child),
						layoutVertically: () => void (child.vertical = true),
						layoutHorizontally: () => void (child.vertical = false),
						topAlignContent: () => void (child.align = 'top'),
						centerAlignContent: () => void (child.align = 'center'),
						bottomAlignContent: () => void (child.align = 'bottom'),
						set size(size: Size) {
							child.size = size;
						},
						set spacing(spacing: number) {
							child.spacing = spacing;
						},
						set backgroundColor(color: Colour) {
							child.background = color;
						},
						set cornerRadius(radius: number) {
							child.cornerRadius = radius;
						},
						set url(url: string) {
							child.url = url;
						}
					},
					'WidgetStack'
				);
			}
		});

		type Root = Extract<Drawn, { kind: 'stack' }>;
		const roots = new WeakMap<object, { root: Root; refresh?: Date; url?: string }>();
		const ListWidget = function () {
			const kept: { root: Root; refresh?: Date; url?: string } = {
				root: { kind: 'stack', children: [], vertical: true }
			};
			const widget = strict(
				{
					...container(kept.root),
					setPadding: (...padding: [number, number, number, number]) =>
						void (kept.root.padding = padding),
					presentMedium: async () => present(),
					addAccessoryWidgetBackground: false,
					set backgroundColor(color: Colour) {
						kept.root.background = color;
					},
					set refreshAfterDate(at: Date) {
						kept.refresh = at;
					},
					set url(url: string) {
						kept.url = url;
					}
				},
				'ListWidget'
			);
			roots.set(widget, kept);
			return widget;
		};

		let shown: object | undefined;
		let completed = false;
		const files = (place: string) => ({
			isFileStoredIniCloud: (path: string) => disk.has(path) && path.startsWith('/icloud'),
			documentsDirectory: () => `${place}/documents`,
			joinPath: (a: string, b: string) => `${a}/${b}`,
			fileExists: (path: string) => disk.has(path),
			readString: (path: string) => disk.get(path) ?? null,
			writeString: (path: string, text: string) => void disk.set(path, text),
			remove: (path: string) => void disk.delete(path)
		});
		const font = (weight: string) => (size: number) => ({ weight, size });
		const globals = {
			Date: Clock,
			Size,
			Color,
			ListWidget,
			Font: strict(
				{
					regularSystemFont: font('regular'),
					mediumSystemFont: font('medium'),
					semiboldSystemFont: font('semibold'),
					boldSystemFont: font('bold')
				},
				'Font'
			),
			SFSymbol: { named: (symbol: string) => ({ image: { symbol } }) },
			Device: { screenSize: () => new Size(width, 874) },
			FileManager: {
				local: () => strict(files('/local'), 'FileManager'),
				iCloud: () => strict(files('/icloud'), 'FileManager')
			},
			Keychain: {
				contains: (key: string) => keychain.has(key),
				get(key: string) {
					const value = keychain.get(key);
					if (value === undefined) throw new Error('not in the Keychain');
					return value;
				},
				set: (key: string, value: string) => void keychain.set(key, value),
				remove: (key: string) => void keychain.delete(key)
			},
			Request: class {
				headers: Record<string, string> = {};
				timeoutInterval = 60;
				response: { statusCode: number } | null = null;
				url: string;
				constructor(url: string) {
					this.url = url;
				}
				async loadString() {
					asked.push({ url: this.url, headers: this.headers });
					const answer = reply((this.headers.Authorization ?? '').replace('Bearer ', ''));
					if (answer === 'unreachable') throw new Error('The request timed out.');
					this.response = { statusCode: answer.status };
					return answer.body;
				}
			},
			Script: {
				setWidget: (widget: object) => void (shown = widget),
				complete: () => void (completed = true)
			},
			config: { runsInWidget: family !== null, widgetFamily: family },
			module: { filename: script }
		};
		// The script waits at its top level, as Scriptable lets it.
		const Async = (async () => {}).constructor as new (
			...args: string[]
		) => (...globals: unknown[]) => Promise<void>;
		const source = this.files.get(this.script) ?? '';
		await new Async(...Object.keys(globals), source)(...Object.values(globals));
		const kept = shown && roots.get(shown);
		if (!kept || !completed) throw new Error('The script drew nothing or never ended.');
		return { ...kept, text: texts(kept.root) };
	}
}

/** Everything that is written, in reading order. */
export function texts(drawn: Drawn): string[] {
	if (drawn.kind === 'text') return [drawn.text];
	return drawn.kind === 'stack' ? drawn.children.flatMap(texts) : [];
}
