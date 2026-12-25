CREATE TABLE `health_note` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`kind` TEXT NOT NULL,
	`text` TEXT NOT NULL,
	`day` TEXT NOT NULL,
	`created_at` TEXT NOT NULL,
	`deleted_at` TEXT,
	CONSTRAINT `health_note_kind_check` CHECK(kind IN ('note', 'question')),
	CONSTRAINT `health_note_text_check` CHECK(length(text) BETWEEN 1 AND 1000),
	CONSTRAINT `health_note_day_check` CHECK(length(day) = 10)
);
--> statement-breakpoint
ALTER TABLE `health_receipt` ADD `arrived_up_to` TEXT;