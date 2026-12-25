CREATE TABLE `zone_change` (
	`seq` INTEGER PRIMARY KEY AUTOINCREMENT,
	`zone` TEXT NOT NULL,
	`since` TEXT,
	CONSTRAINT `zone_change_zone_check` CHECK(length(zone) BETWEEN 1 AND 64)
);
--> statement-breakpoint
ALTER TABLE `training_set` ADD `zone` TEXT;
--> statement-breakpoint
ALTER TABLE `food_log` ADD `logged_at` TEXT;
--> statement-breakpoint
ALTER TABLE `food_log` ADD `zone` TEXT;
--> statement-breakpoint
ALTER TABLE `progress_media` ADD `zone` TEXT;
--> statement-breakpoint
ALTER TABLE `pantry_item` ADD `zone` TEXT;
--> statement-breakpoint
ALTER TABLE `pantry_event` ADD `zone` TEXT;
--> statement-breakpoint
ALTER TABLE `career_lead` ADD `next_zone` TEXT;
--> statement-breakpoint
ALTER TABLE `career_log` ADD `zone` TEXT;
--> statement-breakpoint
ALTER TABLE `body_weight` ADD `zone` TEXT;
--> statement-breakpoint
ALTER TABLE `cook` ADD `zone` TEXT;