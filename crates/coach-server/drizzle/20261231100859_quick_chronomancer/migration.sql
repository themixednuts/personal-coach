-- The invented leads that the app once came with go for good, with their log, where the owner had
-- cleared them. One that was never cleared stays: it may have the owner's own changes.
DELETE FROM `career_log` WHERE `lead_id` IN (SELECT `id` FROM `career_lead` WHERE `sample` = 1 AND `deleted_at` IS NOT NULL);
--> statement-breakpoint
DELETE FROM `career_lead` WHERE `sample` = 1 AND `deleted_at` IS NOT NULL;
--> statement-breakpoint
PRAGMA foreign_keys=OFF;
--> statement-breakpoint
CREATE TABLE `__new_career_lead` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`request_id` TEXT UNIQUE,
	`request_body` TEXT,
	`company` TEXT NOT NULL,
	`role` TEXT NOT NULL,
	`location` TEXT DEFAULT '' NOT NULL,
	`comp` TEXT,
	`stage` TEXT NOT NULL,
	`contact` TEXT,
	`fit` TEXT,
	`evidence` TEXT NOT NULL,
	`next_text` TEXT,
	`next_due_on` TEXT,
	`next_time` TEXT,
	`next_zone` TEXT,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`deleted_at` TEXT,
	`version` INTEGER DEFAULT 1 NOT NULL,
	CONSTRAINT `career_lead_company_check` CHECK(length(company) BETWEEN 1 AND 120),
	CONSTRAINT `career_lead_role_check` CHECK(length(role) BETWEEN 1 AND 160),
	CONSTRAINT `career_lead_location_check` CHECK(length(location) <= 120),
	CONSTRAINT `career_lead_comp_check` CHECK(length(comp) BETWEEN 1 AND 120),
	CONSTRAINT `career_lead_stage_check` CHECK(stage IN ('sourced', 'applied', 'screen', 'interview', 'offer', 'closed')),
	CONSTRAINT `career_lead_fit_check` CHECK(length(fit) BETWEEN 1 AND 2000),
	CONSTRAINT `career_lead_next_text_check` CHECK(length(next_text) BETWEEN 1 AND 300),
	CONSTRAINT `career_lead_next_due_on_check` CHECK(next_due_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
	CONSTRAINT `career_lead_next_time_check` CHECK(next_time GLOB '[0-2][0-9]:[0-5][0-9]'),
	CONSTRAINT `career_lead_version_check` CHECK(version >= 1),
	CONSTRAINT `career_lead_next_step` CHECK((next_text IS NULL) = (next_due_on IS NULL)),
	CONSTRAINT `career_lead_next_time` CHECK(next_time IS NULL OR next_due_on IS NOT NULL),
	CONSTRAINT `career_lead_request` CHECK((request_id IS NULL) = (request_body IS NULL))
);
--> statement-breakpoint
INSERT INTO `__new_career_lead`(`id`, `request_id`, `request_body`, `company`, `role`, `location`, `comp`, `stage`, `contact`, `fit`, `evidence`, `next_text`, `next_due_on`, `next_time`, `next_zone`, `created_at`, `updated_at`, `deleted_at`, `version`) SELECT `id`, `request_id`, `request_body`, `company`, `role`, `location`, `comp`, `stage`, `contact`, `fit`, `evidence`, `next_text`, `next_due_on`, `next_time`, `next_zone`, `created_at`, `updated_at`, `deleted_at`, `version` FROM `career_lead`;
--> statement-breakpoint
DROP TABLE `career_lead`;
--> statement-breakpoint
ALTER TABLE `__new_career_lead` RENAME TO `career_lead`;
--> statement-breakpoint
PRAGMA foreign_keys=ON;
--> statement-breakpoint
CREATE INDEX `career_lead_due` ON `career_lead`(`next_due_on`);
--> statement-breakpoint
ALTER TABLE `recipe` DROP COLUMN `sample`;