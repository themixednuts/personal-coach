CREATE TABLE `supplement` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`request_id` TEXT NOT NULL UNIQUE,
	`payload` TEXT NOT NULL,
	`created_at` TEXT NOT NULL,
	`updated_at` TEXT NOT NULL,
	`deleted_at` TEXT,
	`version` INTEGER DEFAULT 1 NOT NULL,
	CONSTRAINT `supplement_request_id_check` CHECK(length(request_id) BETWEEN 8 AND 64),
	CONSTRAINT `supplement_payload_check` CHECK(json_valid(payload)),
	CONSTRAINT `supplement_version_check` CHECK(version >= 1)
);
--> statement-breakpoint
CREATE TABLE `supplement_taken` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`supplement_id` TEXT NOT NULL,
	`servings_milli` INTEGER NOT NULL,
	`was` TEXT NOT NULL,
	`taken_at` TEXT NOT NULL,
	`zone` TEXT,
	`undone_at` TEXT,
	CONSTRAINT `fk_supplement_taken_supplement_id_supplement_id_fk` FOREIGN KEY (`supplement_id`) REFERENCES `supplement`(`id`),
	CONSTRAINT `supplement_taken_id_check` CHECK(length(id) BETWEEN 8 AND 64),
	CONSTRAINT `supplement_taken_servings_milli_check` CHECK(servings_milli > 0),
	CONSTRAINT `supplement_taken_was_check` CHECK(json_valid(was))
);
--> statement-breakpoint
CREATE INDEX `supplement_taken_when` ON `supplement_taken`(`supplement_id`, `taken_at`);