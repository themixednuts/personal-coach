CREATE TABLE `health_reading` (
	`kind` INTEGER NOT NULL,
	`started_at` INTEGER NOT NULL,
	`id` BLOB NOT NULL,
	`ended_at` INTEGER,
	`value` INTEGER NOT NULL,
	`source_id` INTEGER,
	CONSTRAINT `health_reading_pk` PRIMARY KEY(`kind`, `started_at`, `id`),
	CONSTRAINT `fk_health_reading_source_id_health_source_id_fk` FOREIGN KEY (`source_id`) REFERENCES `health_source`(`id`),
	CONSTRAINT `health_reading_kind_check` CHECK(kind BETWEEN 1 AND 6),
	CONSTRAINT `health_reading_id_check` CHECK(length(id) = 16),
	CONSTRAINT `health_reading_value_check` CHECK(value >= 0),
	CONSTRAINT `health_reading_span` CHECK(ended_at > started_at)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `health_sleep` (
	`started_at` INTEGER NOT NULL,
	`id` BLOB NOT NULL,
	`ended_at` INTEGER NOT NULL,
	`stage` TEXT NOT NULL,
	`source_id` INTEGER,
	CONSTRAINT `health_sleep_pk` PRIMARY KEY(`started_at`, `id`),
	CONSTRAINT `fk_health_sleep_source_id_health_source_id_fk` FOREIGN KEY (`source_id`) REFERENCES `health_source`(`id`),
	CONSTRAINT `health_sleep_id_check` CHECK(length(id) = 16),
	CONSTRAINT `health_sleep_stage_check` CHECK(length(stage) BETWEEN 1 AND 40),
	CONSTRAINT `health_sleep_span` CHECK(ended_at >= started_at)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `health_source` (
	`id` INTEGER PRIMARY KEY,
	`name` TEXT NOT NULL UNIQUE,
	CONSTRAINT `health_source_name_check` CHECK(length(name) BETWEEN 1 AND 120)
);
--> statement-breakpoint
CREATE TABLE `health_deleted` (
	`id` BLOB PRIMARY KEY NOT NULL,
	CONSTRAINT `health_deleted_id_check` CHECK(length(id) = 16)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `health_held` (
	`kind` TEXT NOT NULL,
	`id` TEXT NOT NULL,
	`units` TEXT NOT NULL,
	`record` TEXT NOT NULL,
	`received_at` TEXT NOT NULL,
	CONSTRAINT `health_held_pk` PRIMARY KEY(`kind`, `id`),
	CONSTRAINT `health_held_kind_check` CHECK(length(kind) BETWEEN 1 AND 100),
	CONSTRAINT `health_held_id_check` CHECK(length(id) BETWEEN 1 AND 100),
	CONSTRAINT `health_held_record_check` CHECK(json_valid(record))
) WITHOUT ROWID;
--> statement-breakpoint
PRAGMA foreign_keys=OFF;
--> statement-breakpoint
CREATE TABLE `__new_health_receipt` (
	`kind` TEXT PRIMARY KEY NOT NULL,
	`received_at` TEXT NOT NULL,
	`sender` TEXT,
	`answer` TEXT NOT NULL,
	`problem` TEXT,
	`problem_at` TEXT,
	`dropped_until` TEXT,
	CONSTRAINT `health_receipt_kind_check` CHECK(kind IN ('weight', 'workout', 'sleep_analysis', 'heart_rate', 'resting_heart_rate', 'heart_rate_variability', 'step_count', 'active_energy', 'apple_exercise_time', 'test'))
) WITHOUT ROWID;
--> statement-breakpoint
-- These kinds were answered with success and dropped until now, so the app has to send them again.
INSERT INTO `__new_health_receipt`(`kind`, `received_at`, `sender`, `answer`, `problem`, `problem_at`, `dropped_until`) SELECT `kind`, `received_at`, `sender`, `answer`, `problem`, `problem_at`, CASE WHEN `kind` NOT IN ('weight', 'workout', 'test') THEN `received_at` END FROM `health_receipt` WHERE `kind` <> 'other';
--> statement-breakpoint
DROP TABLE `health_receipt`;
--> statement-breakpoint
ALTER TABLE `__new_health_receipt` RENAME TO `health_receipt`;
--> statement-breakpoint
PRAGMA foreign_keys=ON;