CREATE TABLE `health_sample` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`body_weight_id` TEXT,
	`deleted_at` TEXT,
	CONSTRAINT `fk_health_sample_body_weight_id_body_weight_id_fk` FOREIGN KEY (`body_weight_id`) REFERENCES `body_weight`(`id`),
	CONSTRAINT `health_sample_id_check` CHECK(length(id) BETWEEN 1 AND 100),
	CONSTRAINT `health_sample_says` CHECK(body_weight_id IS NOT NULL OR deleted_at IS NOT NULL)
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
	CONSTRAINT `health_receipt_kind_check` CHECK(kind IN ('weight', 'workout', 'test', 'heart_rate', 'resting_heart_rate', 'heart_rate_variability', 'step_count', 'active_energy', 'apple_exercise_time', 'sleep_analysis', 'other'))
) WITHOUT ROWID;
--> statement-breakpoint
INSERT INTO `__new_health_receipt`(`kind`, `received_at`, `sender`, `answer`, `problem`, `problem_at`) SELECT `kind`, `received_at`, `sender`, `answer`, `problem`, `problem_at` FROM `health_receipt`;
--> statement-breakpoint
DROP TABLE `health_receipt`;
--> statement-breakpoint
ALTER TABLE `__new_health_receipt` RENAME TO `health_receipt`;
--> statement-breakpoint
PRAGMA foreign_keys=ON;
--> statement-breakpoint
PRAGMA foreign_keys=OFF;
--> statement-breakpoint
CREATE TABLE `__new_health_workout` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`external_id` TEXT NOT NULL UNIQUE,
	`activity` TEXT NOT NULL,
	`started_at` TEXT NOT NULL,
	`ended_at` TEXT NOT NULL,
	`active_kcal` INTEGER,
	`avg_bpm` INTEGER,
	`max_bpm` INTEGER,
	`distance_m` INTEGER,
	`source_name` TEXT,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`deleted_at` TEXT,
	CONSTRAINT `health_workout_id_check` CHECK(length(id) BETWEEN 1 AND 64),
	CONSTRAINT `health_workout_external_id_check` CHECK(length(external_id) BETWEEN 1 AND 100),
	CONSTRAINT `health_workout_activity_check` CHECK(length(activity) BETWEEN 1 AND 80),
	CONSTRAINT `health_workout_active_kcal_check` CHECK(active_kcal > 0),
	CONSTRAINT `health_workout_avg_bpm_check` CHECK(avg_bpm > 0),
	CONSTRAINT `health_workout_max_bpm_check` CHECK(max_bpm > 0),
	CONSTRAINT `health_workout_distance_m_check` CHECK(distance_m > 0),
	CONSTRAINT `health_workout_source_name_check` CHECK(length(source_name) BETWEEN 1 AND 120),
	CONSTRAINT `health_workout_span` CHECK(ended_at > started_at)
);
--> statement-breakpoint
INSERT INTO `__new_health_workout`(`id`, `external_id`, `activity`, `started_at`, `ended_at`, `active_kcal`, `avg_bpm`, `distance_m`, `source_name`, `created_at`, `updated_at`, `deleted_at`) SELECT `id`, `external_id`, `activity`, `started_at`, `ended_at`, `active_kcal`, `avg_bpm`, `distance_m`, `source_name`, `created_at`, `updated_at`, `deleted_at` FROM `health_workout`;
--> statement-breakpoint
DROP TABLE `health_workout`;
--> statement-breakpoint
ALTER TABLE `__new_health_workout` RENAME TO `health_workout`;
--> statement-breakpoint
PRAGMA foreign_keys=ON;
--> statement-breakpoint
CREATE INDEX `body_weight_moment` ON `body_weight`(`measured_at`);
--> statement-breakpoint
CREATE INDEX `health_sample_weight` ON `health_sample`(`body_weight_id`);
--> statement-breakpoint
CREATE INDEX `health_workout_started` ON `health_workout`(`deleted_at`, `started_at`);