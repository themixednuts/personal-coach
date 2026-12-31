/** The Settings screens, listed beside the open one on wide screens and on `/more` elsewhere. */
export const settingsScreens = [
	{ href: '/more/setup', label: 'Your setup' },
	{ href: '/goals', label: 'Goals' },
	{ href: '/more/budget', label: 'Budget' },
	{ href: '/more/voice', label: 'Voice' },
	{ href: '/more/health', label: 'Apple Health' },
	{ href: '/more/widget', label: 'iPhone widget' },
	{ href: '/more/devices', label: 'Devices' }
] as const;

export const planScreens = [
	{ href: '/train/plan/goal', label: 'Experience & split' },
	{ href: '/train/plan/schedule', label: 'Schedule' },
	{ href: '/train/plan/places', label: 'Places & equipment' },
	{ href: '/train/plan/limits', label: 'Limitations' },
	{ href: '/train/plan/exercises', label: 'Exercise preferences' },
	{ href: '/train/plan/units', label: 'Units & rest' }
] as const;
