PRAGMA foreign_keys=OFF;
--> statement-breakpoint
CREATE TABLE `__new_device_token` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`name` TEXT NOT NULL,
	`platform` TEXT NOT NULL,
	`token_hash` TEXT NOT NULL UNIQUE,
	`paired_at` TEXT NOT NULL,
	`last_used_at` TEXT,
	CONSTRAINT `device_token_id_check` CHECK(length(id) BETWEEN 1 AND 64),
	CONSTRAINT `device_token_name_check` CHECK(length(name) BETWEEN 1 AND 80),
	CONSTRAINT `device_token_platform_check` CHECK(platform IN ('iphone', 'watch', 'windows', 'appleHealth')),
	CONSTRAINT `device_token_token_hash_check` CHECK(length(token_hash) = 64)
);
--> statement-breakpoint
-- A key for the Shortcuts app is one for Apple Health data, whichever app sends it.
INSERT INTO `__new_device_token`(`id`, `name`, `platform`, `token_hash`, `paired_at`, `last_used_at`) SELECT `id`, `name`, CASE `platform` WHEN 'shortcuts' THEN 'appleHealth' ELSE `platform` END, `token_hash`, `paired_at`, `last_used_at` FROM `device_token`;
--> statement-breakpoint
DROP TABLE `device_token`;
--> statement-breakpoint
ALTER TABLE `__new_device_token` RENAME TO `device_token`;
--> statement-breakpoint
PRAGMA foreign_keys=ON;