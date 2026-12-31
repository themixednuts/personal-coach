// @ts-nocheck
// Personal Coach on the Home Screen and the Lock Screen, for the free app Scriptable.
// Made by Coach in Settings > iPhone widget. One script draws every size, so there is nothing to fill in.
//
// It reads one address of your own Coach and can't change anything. Its key moves to this iPhone's
// Keychain the first time it runs, and is then taken out of this file. The last answer is kept on this
// iPhone, so the widget still shows it, with its time, while Coach can't be reached.

const ADDRESS = '__ADDRESS__';
const HANDED_OVER = '__KEY__';

const KEY = 'personal-coach.widget';
const VERSION = 1;
/** iOS decides when a widget is drawn again; this is only the earliest moment. */
const AGAIN_AFTER_MIN = 15;
const WAIT_SEC = 10;

// ---- The key ----

/** The key, from the Keychain. One that was just handed over goes there first. */
function readKey() {
	if (HANDED_OVER) {
		Keychain.set(KEY, HANDED_OVER);
		forgetHandedOver();
		return HANDED_OVER;
	}
	return Keychain.contains(KEY) ? Keychain.get(KEY) : null;
}

/** Takes the key out of this file, which iCloud may keep. */
function forgetHandedOver() {
	try {
		const local = FileManager.local();
		const files = local.isFileStoredIniCloud(module.filename) ? FileManager.iCloud() : local;
		const source = files.readString(module.filename);
		files.writeString(module.filename, source.replace(`'${HANDED_OVER}'`, "''"));
	} catch {
		// It is tried again the next time.
	}
}

// ---- What Coach says ----

function lastAnswer() {
	const files = FileManager.local();
	return { files, path: files.joinPath(files.documentsDirectory(), `${KEY}.json`) };
}

function recall() {
	try {
		const { files, path } = lastAnswer();
		return files.fileExists(path) ? JSON.parse(files.readString(path)) : null;
	} catch {
		return null;
	}
}

function remember(answer) {
	const { files, path } = lastAnswer();
	if (answer) files.writeString(path, JSON.stringify(answer));
	else if (files.fileExists(path)) files.remove(path);
}

/**
 * The newest answer there is, or why there is none. When the key was removed in Coach, this iPhone
 * forgets it and what it had read.
 */
async function ask() {
	const key = readKey();
	if (!key) return { trouble: 'noKey' };
	try {
		const request = new Request(`${ADDRESS}/v1/glance`);
		request.headers = { Authorization: `Bearer ${key}`, Accept: 'application/json' };
		request.timeoutInterval = WAIT_SEC;
		const text = await request.loadString();
		const status = request.response.statusCode;
		if (status === 401 || status === 403) {
			Keychain.remove(KEY);
			remember(null);
			return { trouble: 'noKey' };
		}
		if (status === 200) {
			const answer = JSON.parse(text);
			if (answer.version > VERSION) return { trouble: 'old' };
			if (answer.version === VERSION) {
				remember(answer);
				return { answer };
			}
		}
	} catch {
		// Offline, the PC is off, or Tailscale is.
	}
	const answer = recall();
	return answer ? { answer, away: true } : { trouble: 'away' };
}

const TROUBLE = {
	noKey: {
		short: 'Set up in Coach',
		title: 'Not connected',
		text: 'Open Coach, then Settings › iPhone widget, and send it again.'
	},
	old: {
		short: 'Update in Coach',
		title: 'Coach was updated',
		text: 'Open Coach, then Settings › iPhone widget, and send it again.'
	},
	away: {
		short: 'No answer yet',
		title: "Coach didn't answer",
		text: 'Check that your PC and Tailscale are on. It tries again by itself.'
	}
};

// ---- Words ----

const WEEKDAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const now = new Date();

const two = (n) => String(n).padStart(2, '0');
const time = (at) => `${two(at.getHours())}:${two(at.getMinutes())}`;
/** A day as Coach writes it, or the one a moment is on here. */
const dayOf = (day) => {
	const [year, month, date] = day.split('-').map(Number);
	return new Date(year, month - 1, date);
};
const startOf = (at) => new Date(at.getFullYear(), at.getMonth(), at.getDate());
/** Whole days from today. Rounded, because a day with a clock change isn't 24 hours. */
const daysAway = (at) => Math.round((startOf(at) - startOf(now)) / 86_400_000);

function dayWord(at) {
	const away = daysAway(at);
	if (away === 0) return 'Today';
	if (away === 1) return 'Tomorrow';
	if (Math.abs(away) < 7) return WEEKDAYS[at.getDay()];
	return `${MONTHS[at.getMonth()]} ${at.getDate()}`;
}
/** 14:05, with its day when that isn't today. */
const moment = (iso) => {
	const at = new Date(iso);
	return daysAway(at) === 0 ? time(at) : `${dayWord(at)} ${time(at)}`;
};
const thousands = (n) => String(n).replace(/\B(?=(\d{3})+$)/g, ',');

/** What to say about the workout: the open one, else the next. */
function workoutWords({ workout }) {
	if (!workout) return null;
	const { state, title, place, since, day, minutes } = workout;
	const takes = `${minutes} min`;
	const when = {
		going: () => ({
			label: 'Workout open',
			detail: `since ${moment(since)}`,
			brief: `since ${moment(since)}`,
			inline: `Workout since ${moment(since)}`,
			symbol: 'figure.strengthtraining.traditional'
		}),
		paused: () => ({
			label: 'Workout paused',
			detail: `since ${moment(since)}`,
			brief: `paused ${moment(since)}`,
			inline: `Paused at ${moment(since)}`,
			symbol: 'pause.fill',
			// Under its sign.
			tiny: moment(since)
		}),
		left: () => ({
			label: 'Not finished yet',
			detail: `since ${moment(since)}`,
			brief: 'not finished',
			inline: 'Workout not finished',
			symbol: 'flag.checkered'
		}),
		next: () => {
			const next = { label: 'Next workout', symbol: 'dumbbell.fill' };
			if (!day) return { ...next, detail: takes, brief: takes, inline: title };
			const at = dayOf(day);
			// Kept from an earlier day: what became of it isn't known here.
			if (daysAway(at) < 0) return null;
			const word = dayWord(at);
			return {
				...next,
				detail: `${word} · ${takes}`,
				brief: word,
				inline: `${title} ${daysAway(at) ? WEEKDAYS[at.getDay()] : 'today'}`
			};
		}
	}[state]?.();
	return when ? { title, place, ...when } : null;
}

/** An amount eaten and its range, as far as Coach knows them. */
function amountWords(name, logged, amount, about) {
	if (!amount) return null;
	const { eaten, unit, unknown, range } = amount;
	const goal = !range
		? null
		: range.low === range.high
			? `${thousands(range.high)} ${unit}`
			: `${thousands(range.low)}–${thousands(range.high)} ${unit}`;
	if (!logged && !goal) return null;
	if (!logged)
		return { name, range, value: 'Nothing logged', of: `of ${goal}`, brief: `0 of ${goal}`, eaten };
	const value = `${unknown ? 'at least ' : ''}${about ? 'about ' : ''}${thousands(eaten)}`;
	return {
		name,
		range,
		value: goal ? value : `${value} ${unit}`,
		of: goal ? `of ${goal}` : 'so far',
		brief: goal ? `${value} of ${goal}` : `${value} ${unit}`,
		short: `${about ? '~' : ''}${thousands(eaten)}${unknown ? '+' : ''} ${unit}`,
		eaten
	};
}

/** What was eaten and what is ahead are of one day, and say nothing about the next. */
const ofToday = ({ day }) => daysAway(dayOf(day)) === 0;

function foodWords(answer) {
	if (!answer.food || !ofToday(answer)) return [];
	const { logged, protein, energy, estimated } = answer.food;
	const words = (name, amount, estimate) =>
		amountWords(name, logged, amount) ?? amountWords(name, logged, estimate, true);
	return [
		words('Protein', protein, estimated?.protein),
		words('Energy', energy, estimated?.energy)
	].filter(Boolean);
}

/** What is still to do today, without what is over since Coach answered. */
function aheadWords(answer) {
	if (!ofToday(answer)) return [];
	const over = ({ at, minutes }) => {
		if (!at || !minutes) return false;
		const [hour, minute] = at.split(':').map(Number);
		return hour * 60 + minute + minutes <= now.getHours() * 60 + now.getMinutes();
	};
	return answer.ahead
		.filter((one) => !over(one))
		.map(({ title, at, kind, path }) => {
			// Only a name would leave open what it is.
			const mark = at ?? { dinner: 'Dinner', bill: 'Bill' }[kind] ?? null;
			return { title, mark, path, line: mark ? `${mark} ${title}` : title };
		});
}

// ---- Looks ----

const both = (light, dark) => Color.dynamic(new Color(light), new Color(dark));
const look = {
	surface: both('#ffffff', '#17181c'),
	ink: both('#0b0b0f', '#f4f4f5'),
	ink2: both('#4a4d55', '#b6b8bf'),
	ink3: both('#646872', '#8f929a'),
	line: both('#ebecef', '#25272c'),
	track: both('#e3e5e9', '#2e3036'),
	accent: both('#c2410c', '#ff8a4c'),
	Protein: { fill: both('#e8604c', '#ff917f'), range: both('#f6b9ae', '#7a3f35') },
	Energy: { fill: both('#4f7cf7', '#7c9dff'), range: both('#b9caf9', '#34467f') }
};

function write(
	parent,
	text,
	size,
	{ color = look.ink, weight = 'regular', lines = 1, shrink = 0.8 } = {}
) {
	const line = parent.addText(text);
	line.font = Font[`${weight}SystemFont`](size);
	if (color) line.textColor = color;
	line.lineLimit = lines;
	line.minimumScaleFactor = shrink;
	return line;
}

const row = (parent, path) => {
	const stack = parent.addStack();
	stack.centerAlignContent();
	if (path) stack.url = ADDRESS + path;
	return stack;
};
const column = (parent, path) => {
	const stack = row(parent, path);
	stack.topAlignContent();
	stack.layoutVertically();
	return stack;
};

/** How far, and where the range begins. It ends where the range does. */
function bar(parent, { name, eaten, range }, width) {
	if (!range) return;
	const done = Math.min(eaten / range.high, 1) * width;
	const start = (range.low / range.high) * width;
	const track = parent.addStack();
	track.size = new Size(width, 6);
	track.cornerRadius = 3;
	for (const [length, color] of [
		[done, look[name].fill],
		[Math.max(0, start - done), look.track],
		[width - Math.max(done, start), look[name].range]
	]) {
		if (length < 0.5) continue;
		const part = track.addStack();
		part.size = new Size(length, 6);
		part.backgroundColor = color;
		part.addSpacer(null);
	}
}

/** The room inside a widget. A phone's widgets differ by its screen, and this is never too wide. */
function room(family) {
	const { width, height } = Device.screenSize();
	const screen = Math.min(width, height);
	const small = screen >= 414 ? 169 : screen >= 390 ? 158 : 148;
	const wide = screen >= 414 ? 360 : screen >= 390 ? 338 : 321;
	return (family === 'small' ? small : wide) - 2 * PADDING;
}
const PADDING = 14;

function asOf(parent, { answer, away }, size = 11) {
	const line = row(parent);
	line.spacing = 3;
	if (away) {
		const off = line.addImage(SFSymbol.named('wifi.slash').image);
		off.imageSize = new Size(size, size);
		off.tintColor = look.ink3;
	}
	write(line, `as of ${moment(answer.at)}`, size, { color: look.ink3 });
}

function workoutPart(parent, answer, size, place = true) {
	const words = workoutWords(answer);
	const part = column(parent, words ? answer.workout.path : '/train');
	write(part, words?.label ?? 'Workout', 12, { color: look.accent, weight: 'semibold' });
	part.addSpacer(2);
	write(part, words?.title ?? 'None planned', size, { weight: 'bold', lines: 2, shrink: 0.7 });
	if (words) {
		part.addSpacer(2);
		write(part, words.detail, 13, { color: look.ink2 });
		if (words.place && place) write(part, words.place, 13, { color: look.ink2 });
	}
}

function foodPart(parent, amount, width) {
	const part = column(parent, '/food');
	const line = part.addStack();
	line.size = new Size(width, 0);
	line.bottomAlignContent();
	write(line, amount.name, 12, { color: look.ink2, weight: 'medium' });
	line.addSpacer(null);
	write(line, amount.value, 13, { weight: 'semibold' });
	part.addSpacer(3);
	bar(part, amount, width);
	part.addSpacer(3);
	write(part, amount.of, 11, { color: look.ink3 });
}

function aheadPart(parent, { title, mark, path }, { width, lines = 1 } = {}) {
	const line = row(parent, path);
	if (width) line.size = new Size(width, 0);
	line.spacing = 6;
	if (lines > 1) line.topAlignContent();
	if (mark) {
		// Its own room, so a long title never cuts the time.
		const clock = line.addStack();
		clock.size = new Size(44, 0);
		write(clock, mark, 13, { color: look.ink2, weight: 'semibold' });
		clock.addSpacer(null);
	}
	write(line, title, 13, { lines });
	line.addSpacer(null);
}

// ---- Sizes ----

function small(widget, found) {
	const food = foodWords(found.answer);
	const [ahead] = aheadWords(found.answer);
	workoutPart(widget, found.answer, 17, false);
	widget.addSpacer(null);
	if (food.length) {
		const [first] = food;
		const line = row(widget);
		line.spacing = 4;
		write(line, first.name, 11, { color: look.ink2, weight: 'medium', shrink: 0.7 });
		line.addSpacer(null);
		write(line, first.brief, 11, { weight: 'semibold', shrink: 0.7 });
		widget.addSpacer(3);
		bar(widget, first, room('small'));
		widget.addSpacer(5);
	} else if (ahead) {
		write(widget, ahead.line, 12, { lines: 2 });
		widget.addSpacer(4);
	}
	asOf(widget, found);
}

function medium(widget, found) {
	const food = foodWords(found.answer);
	const ahead = aheadWords(found.answer);
	const gap = 16;
	const half = (room('medium') - gap) / 2;
	const parts = widget.addStack();
	const left = column(parts);
	const both = food.length || ahead.length;
	left.size = new Size(both ? half : room('medium'), 0);
	workoutPart(left, found.answer, 17);
	if (both) {
		parts.addSpacer(gap);
		const right = column(parts);
		right.size = new Size(half, 0);
		if (food.length)
			for (const amount of food) {
				if (amount !== food[0]) right.addSpacer(6);
				foodPart(right, amount, half);
			}
		else {
			write(right, 'Today', 12, { color: look.ink2, weight: 'semibold' });
			// Half as wide as the other sizes: long titles get a second line each, so one fewer fits.
			const long = ahead.slice(0, 3).some(({ title }) => title.length > 14);
			for (const one of ahead.slice(0, long ? 2 : 3)) {
				right.addSpacer(4);
				aheadPart(right, one, { lines: long ? 2 : 1 });
			}
		}
	}
	widget.addSpacer(null);
	const foot = row(widget);
	foot.spacing = 8;
	// The room beside it is for `as of Wed 14:05`.
	if (food.length && ahead.length)
		aheadPart(foot, ahead[0], { width: room('medium') - 122, lines: 2 });
	foot.addSpacer(null);
	asOf(foot, found);
}

function large(widget, found) {
	const food = foodWords(found.answer);
	const ahead = aheadWords(found.answer);
	const width = room('large');
	const line = () => {
		widget.addSpacer(9);
		const rule = widget.addStack();
		rule.size = new Size(width, 1);
		rule.backgroundColor = look.line;
		rule.addSpacer(null);
		widget.addSpacer(9);
	};
	workoutPart(widget, found.answer, 22);
	if (food.length) line();
	for (const amount of food) {
		if (amount !== food[0]) widget.addSpacer(8);
		foodPart(widget, amount, width);
	}
	if (ahead.length) {
		line();
		write(widget, 'Today', 12, { color: look.ink2, weight: 'semibold' });
		for (const one of ahead.slice(0, food.length ? 3 : 5)) {
			widget.addSpacer(6);
			aheadPart(widget, one);
		}
	}
	widget.addSpacer(null);
	asOf(widget, found);
}

/** One line above the clock. */
function inline(widget, found) {
	const words = workoutWords(found.answer);
	const [food] = foodWords(found.answer);
	const said = words?.inline ?? (food ? `${food.name} ${food.brief}` : 'No workout');
	widget.addText(`${said}, as of ${moment(found.answer.at)}`);
}

/** On the Lock Screen iOS picks the colours. */
function rectangular(widget, found) {
	const words = workoutWords(found.answer);
	const [food] = foodWords(found.answer);
	const [ahead] = aheadWords(found.answer);
	const plain = { color: null, shrink: 0.7 };
	write(widget, words?.title ?? 'No workout planned', 15, { ...plain, weight: 'semibold' });
	const second = [words?.brief, food ? `${food.name} ${food.brief}` : ahead?.line].filter(Boolean);
	if (second.length) write(widget, second.join(' · '), 13, { ...plain, shrink: 0.6 });
	write(widget, `as of ${moment(found.answer.at)}`, 12, plain).textOpacity = 0.7;
}

/** The open workout, else the protein so far, else the next workout. */
function circular(widget, found) {
	widget.addAccessoryWidgetBackground = true;
	const words = workoutWords(found.answer);
	const food = foodWords(found.answer).find(({ short }) => short);
	const open = words && found.answer.workout.state !== 'next';
	const center = (add) => {
		const line = widget.addStack();
		line.addSpacer(null);
		add(line);
		line.addSpacer(null);
	};
	const plain = { color: null, shrink: 0.6 };
	if (open || !food) {
		center((line) => {
			const icon = line.addImage(SFSymbol.named(words?.symbol ?? 'dumbbell.fill').image);
			icon.imageSize = new Size(16, 16);
		});
		center((line) =>
			write(line, words?.tiny ?? words?.brief ?? 'none', 11, { ...plain, weight: 'semibold' })
		);
	} else {
		center((line) => write(line, food.short, 16, { ...plain, weight: 'bold' }));
		center((line) => write(line, food.name.toLowerCase(), 10, plain));
	}
	center((line) => (write(line, `as of ${moment(found.answer.at)}`, 9, plain).textOpacity = 0.7));
}

const SIZES = {
	small,
	medium,
	large,
	extraLarge: large,
	extraLargePortrait: large,
	accessoryInline: inline,
	accessoryRectangular: rectangular,
	accessoryCircular: circular
};

function sayTrouble(widget, family, { short, title, text }) {
	if (family === 'accessoryInline' || family === 'accessoryCircular') return widget.addText(short);
	const accessory = family === 'accessoryRectangular';
	write(widget, title, accessory ? 14 : 16, {
		color: accessory ? null : look.ink,
		weight: 'semibold',
		lines: 2
	});
	widget.addSpacer(accessory ? 1 : 4);
	write(widget, accessory ? short : text, 12, { color: accessory ? null : look.ink2, lines: 5 });
	if (!accessory) widget.addSpacer(null);
}

async function draw(family) {
	const found = await ask();
	const widget = new ListWidget();
	widget.refreshAfterDate = new Date(Date.now() + AGAIN_AFTER_MIN * 60_000);
	widget.url =
		ADDRESS +
		(found.answer
			? workoutWords(found.answer)
				? found.answer.workout.path
				: '/'
			: '/more/widget');
	if (!family.startsWith('accessory')) {
		widget.backgroundColor = look.surface;
		widget.setPadding(PADDING, PADDING, PADDING, PADDING);
	}
	if (found.answer) SIZES[family](widget, found);
	else sayTrouble(widget, family, TROUBLE[found.trouble]);
	return widget;
}

const widget = await draw(config.widgetFamily ?? 'medium');
Script.setWidget(widget);
// Opened in Scriptable, it shows what the widget will.
if (!config.runsInWidget) await widget.presentMedium();
Script.complete();
