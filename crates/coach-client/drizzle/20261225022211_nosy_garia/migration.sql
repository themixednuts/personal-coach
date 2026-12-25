ALTER TABLE `pending_mutation` ADD `zone` TEXT;
--> statement-breakpoint
ALTER TABLE `sync_state` ADD `told_zone` TEXT;