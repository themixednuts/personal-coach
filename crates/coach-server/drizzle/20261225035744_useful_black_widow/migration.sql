CREATE TABLE `planned_days` (
	`since` TEXT PRIMARY KEY NOT NULL,
	`days` TEXT NOT NULL,
	CONSTRAINT `planned_days_since_check` CHECK(since GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
	CONSTRAINT `planned_days_days_check` CHECK(json_valid(days))
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `workout_skip` (
	`day` TEXT PRIMARY KEY NOT NULL,
	`said_at` TEXT NOT NULL,
	CONSTRAINT `workout_skip_day_check` CHECK(day GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]')
) WITHOUT ROWID;
--> statement-breakpoint
ALTER TABLE `workout_session` ADD `logged_at` TEXT;