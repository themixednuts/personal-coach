CREATE TABLE `plan_answer` (
	`key` TEXT PRIMARY KEY NOT NULL,
	`answer` TEXT NOT NULL,
	`load_tenths_lb` INTEGER,
	`answered_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `plan_answer_key_check` CHECK(length(key) BETWEEN 1 AND 200),
	CONSTRAINT `plan_answer_answer_check` CHECK(answer IN ('accepted', 'refused', 'instead')),
	CONSTRAINT `plan_answer_load_tenths_lb_check` CHECK(load_tenths_lb BETWEEN 1 AND 15000),
	CONSTRAINT `plan_answer_load` CHECK((answer = 'instead') = (load_tenths_lb IS NOT NULL))
);