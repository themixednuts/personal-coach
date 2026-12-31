type Summary = {
	readonly setsLogged: number;
	readonly finishedSessions: readonly {
		readonly startedAt: string;
		readonly finishedAt: string;
		readonly loggedAt?: string;
		readonly ofEveningBefore: boolean;
		readonly sets: number;
	}[];
};

/**
 * The finished workouts that count for now, and their sets. One done after midnight was the
 * evening's: it counts until the owner has slept (`stillUp`), and then today's is open again.
 */
export function workoutsNow({ finishedSessions, setsLogged }: Summary, stillUp: boolean) {
	const late = finishedSessions.filter((session) => session.ofEveningBefore);
	const count = (sessions: typeof late) => sessions.reduce((sum, session) => sum + session.sets, 0);
	if (stillUp && late.length) return { finished: late, sets: count(late) };
	return {
		finished: finishedSessions.filter((session) => !session.ofEveningBefore),
		sets: setsLogged - count(late)
	};
}
