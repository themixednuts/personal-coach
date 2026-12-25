CREATE TABLE `setup_mark` (
	`question` TEXT PRIMARY KEY NOT NULL,
	`mark` TEXT NOT NULL,
	`marked_at` TEXT NOT NULL,
	CONSTRAINT `setup_mark_question_check` CHECK(length(question) BETWEEN 1 AND 80),
	CONSTRAINT `setup_mark_mark_check` CHECK(mark IN ('answered', 'skipped', 'dismissed'))
);