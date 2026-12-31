CREATE TABLE `workout_pause` (
	`id` INTEGER PRIMARY KEY AUTOINCREMENT,
	`workout_session_id` TEXT NOT NULL,
	`started_at` TEXT NOT NULL,
	`ended_at` TEXT,
	`reason` TEXT NOT NULL,
	CONSTRAINT `fk_workout_pause_workout_session_id_workout_session_id_fk` FOREIGN KEY (`workout_session_id`) REFERENCES `workout_session`(`id`),
	CONSTRAINT `workout_pause_reason_check` CHECK(reason IN ('owner', 'idle', 'finished'))
);
--> statement-breakpoint
ALTER TABLE `workout_session` ADD `touched_at` TEXT;
--> statement-breakpoint
ALTER TABLE `workout_session` ADD `rest_started_at` TEXT;
--> statement-breakpoint
ALTER TABLE `workout_session` ADD `rest_sec` INTEGER;
--> statement-breakpoint
CREATE INDEX `workout_pause_session` ON `workout_pause`(`workout_session_id`, `started_at`);