CREATE TABLE `pantry_event` (
	`seq` INTEGER PRIMARY KEY AUTOINCREMENT,
	`request_id` TEXT NOT NULL UNIQUE,
	`item_id` TEXT NOT NULL,
	`kind` TEXT NOT NULL,
	`amount_milli` INTEGER,
	`amount_unit` TEXT,
	`unit` TEXT NOT NULL,
	`change_milli` INTEGER,
	`before_milli` INTEGER,
	`after_milli` INTEGER,
	`approximate` INTEGER DEFAULT 0 NOT NULL,
	`basis` TEXT,
	`before` TEXT,
	`cook_id` TEXT,
	`undoes` INTEGER UNIQUE,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `fk_pantry_event_item_id_pantry_item_id_fk` FOREIGN KEY (`item_id`) REFERENCES `pantry_item`(`id`),
	CONSTRAINT `fk_pantry_event_cook_id_cook_id_fk` FOREIGN KEY (`cook_id`) REFERENCES `cook`(`id`),
	CONSTRAINT `fk_pantry_event_undoes_pantry_event_seq_fk` FOREIGN KEY (`undoes`) REFERENCES `pantry_event`(`seq`),
	CONSTRAINT `pantry_event_request_id_check` CHECK(length(request_id) BETWEEN 1 AND 200),
	CONSTRAINT `pantry_event_kind_check` CHECK(kind IN ('added', 'used', 'cooked', 'counted', 'checked', 'threwOut', 'moved', 'opened', 'edited', 'removed', 'restored', 'undone')),
	CONSTRAINT `pantry_event_amount_milli_check` CHECK(amount_milli > 0),
	CONSTRAINT `pantry_event_before_milli_check` CHECK(before_milli >= 0),
	CONSTRAINT `pantry_event_after_milli_check` CHECK(after_milli >= 0),
	CONSTRAINT `pantry_event_before_check` CHECK(json_valid(before)),
	CONSTRAINT `pantry_event_undone` CHECK((kind = 'undone') = (undoes IS NOT NULL))
);
--> statement-breakpoint
CREATE TABLE `shopping_item` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`request_id` TEXT NOT NULL UNIQUE,
	`name` TEXT NOT NULL,
	`key` TEXT NOT NULL,
	`quantity_milli` INTEGER,
	`unit` TEXT,
	`reason` TEXT NOT NULL,
	`recipe_id` TEXT,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`ticked_at` TEXT,
	`item_id` TEXT,
	`deleted_at` TEXT,
	`version` INTEGER DEFAULT 1 NOT NULL,
	CONSTRAINT `fk_shopping_item_recipe_id_recipe_id_fk` FOREIGN KEY (`recipe_id`) REFERENCES `recipe`(`id`),
	CONSTRAINT `fk_shopping_item_item_id_pantry_item_id_fk` FOREIGN KEY (`item_id`) REFERENCES `pantry_item`(`id`),
	CONSTRAINT `shopping_item_request_id_check` CHECK(length(request_id) BETWEEN 8 AND 200),
	CONSTRAINT `shopping_item_name_check` CHECK(length(name) BETWEEN 1 AND 120),
	CONSTRAINT `shopping_item_quantity_milli_check` CHECK(quantity_milli > 0),
	CONSTRAINT `shopping_item_unit_check` CHECK(length(unit) BETWEEN 1 AND 24),
	CONSTRAINT `shopping_item_reason_check` CHECK(reason IN ('recipe', 'ranOut', 'manual')),
	CONSTRAINT `shopping_item_version_check` CHECK(version >= 1),
	CONSTRAINT `shopping_item_amount` CHECK((quantity_milli IS NULL) = (unit IS NULL))
);
--> statement-breakpoint
CREATE TABLE `cook` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`recipe_id` TEXT NOT NULL,
	`step` INTEGER DEFAULT 1 NOT NULL,
	`scale_milli` INTEGER DEFAULT 1000 NOT NULL,
	`timers` TEXT NOT NULL,
	`started_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`abandoned_at` TEXT,
	`finished_at` TEXT,
	`undone_at` TEXT,
	`day` TEXT,
	`request_body` TEXT,
	`response` TEXT,
	`serving` TEXT,
	`version` INTEGER DEFAULT 1 NOT NULL,
	CONSTRAINT `fk_cook_recipe_id_recipe_id_fk` FOREIGN KEY (`recipe_id`) REFERENCES `recipe`(`id`),
	CONSTRAINT `cook_id_check` CHECK(length(id) BETWEEN 8 AND 64),
	CONSTRAINT `cook_step_check` CHECK(step >= 1),
	CONSTRAINT `cook_scale_milli_check` CHECK(scale_milli BETWEEN 1 AND 100000),
	CONSTRAINT `cook_timers_check` CHECK(json_valid(timers)),
	CONSTRAINT `cook_day_check` CHECK(day GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
	CONSTRAINT `cook_response_check` CHECK(json_valid(response)),
	CONSTRAINT `cook_serving_check` CHECK(json_valid(serving)),
	CONSTRAINT `cook_version_check` CHECK(version >= 1),
	CONSTRAINT `cook_finished` CHECK((finished_at IS NULL) = (response IS NULL) AND (finished_at IS NULL OR abandoned_at IS NULL))
);
--> statement-breakpoint
PRAGMA foreign_keys=OFF;
--> statement-breakpoint
CREATE TABLE `__new_pantry_item` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`request_id` TEXT NOT NULL UNIQUE,
	`request_body` TEXT NOT NULL,
	`product_id` TEXT,
	`gtin` TEXT,
	`name` TEXT NOT NULL,
	`quantity_milli` INTEGER,
	`unit` TEXT NOT NULL,
	`location` TEXT NOT NULL,
	`expires_on` TEXT,
	`added_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`deleted_at` TEXT,
	`version` INTEGER DEFAULT 1 NOT NULL,
	`approximate` INTEGER DEFAULT 0 NOT NULL,
	`opened_on` TEXT,
	`each_milli` INTEGER,
	`each_unit` TEXT,
	`cook_id` TEXT,
	CONSTRAINT `fk_pantry_item_product_id_food_product_id_fk` FOREIGN KEY (`product_id`) REFERENCES `food_product`(`id`),
	CONSTRAINT `fk_pantry_item_cook_id_cook_id_fk` FOREIGN KEY (`cook_id`) REFERENCES `cook`(`id`),
	CONSTRAINT `pantry_item_gtin_check` CHECK(length(gtin) = 14 AND gtin NOT GLOB '*[^0-9]*'),
	CONSTRAINT `pantry_item_name_check` CHECK(length(name) BETWEEN 1 AND 120),
	CONSTRAINT `pantry_item_quantity_milli_check` CHECK(quantity_milli >= 0),
	CONSTRAINT `pantry_item_unit_check` CHECK(length(unit) BETWEEN 1 AND 24),
	CONSTRAINT `pantry_item_location_check` CHECK(location IN ('pantry', 'fridge', 'freezer')),
	CONSTRAINT `pantry_item_expires_on_check` CHECK(expires_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
	CONSTRAINT `pantry_item_version_check` CHECK(version >= 1),
	CONSTRAINT `pantry_item_opened_on_check` CHECK(opened_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
	CONSTRAINT `pantry_item_each_milli_check` CHECK(each_milli > 0),
	CONSTRAINT `pantry_item_each_unit_check` CHECK(length(each_unit) BETWEEN 1 AND 24),
	CONSTRAINT `pantry_item_each` CHECK((each_milli IS NULL) = (each_unit IS NULL))
);
--> statement-breakpoint
INSERT INTO `__new_pantry_item`(`id`, `request_id`, `request_body`, `product_id`, `gtin`, `name`, `quantity_milli`, `unit`, `location`, `expires_on`, `added_at`, `updated_at`, `deleted_at`, `version`) SELECT `id`, `request_id`, `request_body`, `product_id`, `gtin`, `name`, `quantity_milli`, `unit`, `location`, `expires_on`, `added_at`, `updated_at`, `deleted_at`, `version` FROM `pantry_item`;
--> statement-breakpoint
DROP TABLE `pantry_item`;
--> statement-breakpoint
ALTER TABLE `__new_pantry_item` RENAME TO `pantry_item`;
--> statement-breakpoint
PRAGMA foreign_keys=ON;
--> statement-breakpoint
PRAGMA foreign_keys=OFF;
--> statement-breakpoint
CREATE TABLE `__new_sync_change` (
	`seq` INTEGER PRIMARY KEY AUTOINCREMENT,
	`entity_type` TEXT NOT NULL,
	`entity_id` TEXT NOT NULL,
	`op` TEXT NOT NULL,
	`changed_at` TEXT NOT NULL,
	CONSTRAINT `sync_change_entity_type_check` CHECK(entity_type IN ('trainingPlan', 'workoutSession', 'trainingSet', 'personalGoal', 'foodLog', 'pantryItem', 'shoppingItem', 'recipe', 'careerLead', 'bodyWeight', 'scheduleDone', 'healthDevice', 'appPreferences')),
	CONSTRAINT `sync_change_entity_id_check` CHECK(length(entity_id) BETWEEN 1 AND 200),
	CONSTRAINT `sync_change_op_check` CHECK(op IN ('upsert', 'delete'))
);
--> statement-breakpoint
INSERT INTO `__new_sync_change`(`seq`, `entity_type`, `entity_id`, `op`, `changed_at`) SELECT `seq`, `entity_type`, `entity_id`, `op`, `changed_at` FROM `sync_change`;
--> statement-breakpoint
UPDATE sqlite_sequence SET seq = (SELECT seq FROM sqlite_sequence WHERE name = 'sync_change') WHERE name = '__new_sync_change' AND EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'sync_change');
--> statement-breakpoint
INSERT INTO sqlite_sequence (name, seq) SELECT '__new_sync_change', seq FROM sqlite_sequence WHERE name = 'sync_change' AND NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = '__new_sync_change');
--> statement-breakpoint
DROP TABLE `sync_change`;
--> statement-breakpoint
ALTER TABLE `__new_sync_change` RENAME TO `sync_change`;
--> statement-breakpoint
PRAGMA foreign_keys=ON;
--> statement-breakpoint
PRAGMA foreign_keys=OFF;
--> statement-breakpoint
CREATE TABLE `__new_training_set` (
	`id` INTEGER PRIMARY KEY AUTOINCREMENT,
	`request_id` TEXT NOT NULL UNIQUE,
	`exercise_id` TEXT NOT NULL,
	`reps` INTEGER,
	`duration_sec` INTEGER,
	`load_tenths_lb` INTEGER,
	`rpe_tenths` INTEGER,
	`recorded_at` TEXT DEFAULT CURRENT_TIMESTAMP NOT NULL,
	`performed_at` TEXT,
	`workout_session_id` TEXT,
	`kind` TEXT DEFAULT 'work' NOT NULL,
	`side` TEXT,
	`load_mode` TEXT,
	`load_kg_hundredths` INTEGER,
	`version` INTEGER DEFAULT 1 NOT NULL,
	`updated_at` TEXT,
	`deleted_at` TEXT,
	CONSTRAINT `fk_training_set_workout_session_id_workout_session_id_fk` FOREIGN KEY (`workout_session_id`) REFERENCES `workout_session`(`id`),
	CONSTRAINT `training_set_reps_check` CHECK(reps BETWEEN 1 AND 1000),
	CONSTRAINT `training_set_duration_sec_check` CHECK(duration_sec BETWEEN 1 AND 3600),
	CONSTRAINT `training_set_load_tenths_lb_check` CHECK(load_tenths_lb BETWEEN 0 AND 15000),
	CONSTRAINT `training_set_rpe_tenths_check` CHECK(rpe_tenths BETWEEN 10 AND 100 AND rpe_tenths % 5 = 0),
	CONSTRAINT `training_set_kind_check` CHECK(kind IN ('work', 'warmup')),
	CONSTRAINT `training_set_side_check` CHECK(side IN ('left', 'right')),
	CONSTRAINT `training_set_load_mode_check` CHECK(load_mode IN ('added', 'assisted')),
	CONSTRAINT `training_set_load_kg_hundredths_check` CHECK(load_kg_hundredths BETWEEN 0 AND 100000),
	CONSTRAINT `training_set_version_check` CHECK(version >= 1),
	CONSTRAINT `training_set_effort` CHECK((reps IS NULL) <> (duration_sec IS NULL))
);
--> statement-breakpoint
INSERT INTO `__new_training_set`(`id`, `request_id`, `exercise_id`, `reps`, `duration_sec`, `load_tenths_lb`, `rpe_tenths`, `recorded_at`, `performed_at`, `workout_session_id`) SELECT `id`, `request_id`, `exercise_id`, `reps`, `duration_sec`, `load_tenths_lb`, `rpe_tenths`, `recorded_at`, `performed_at`, `workout_session_id` FROM `training_set`;
--> statement-breakpoint
UPDATE sqlite_sequence SET seq = (SELECT seq FROM sqlite_sequence WHERE name = 'training_set') WHERE name = '__new_training_set' AND EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'training_set');
--> statement-breakpoint
INSERT INTO sqlite_sequence (name, seq) SELECT '__new_training_set', seq FROM sqlite_sequence WHERE name = 'training_set' AND NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = '__new_training_set');
--> statement-breakpoint
DROP TABLE `training_set`;
--> statement-breakpoint
ALTER TABLE `__new_training_set` RENAME TO `training_set`;
--> statement-breakpoint
PRAGMA foreign_keys=ON;
--> statement-breakpoint
ALTER TABLE `workout_session` ADD `deleted_at` TEXT;
--> statement-breakpoint
CREATE INDEX `pantry_event_item` ON `pantry_event`(`item_id`, `seq`);
--> statement-breakpoint
CREATE INDEX `pantry_event_cook` ON `pantry_event`(`cook_id`);
--> statement-breakpoint
CREATE UNIQUE INDEX `shopping_item_recipe` ON `shopping_item`(`recipe_id`, `key`) WHERE recipe_id IS NOT NULL AND ticked_at IS NULL AND deleted_at IS NULL;
--> statement-breakpoint
CREATE UNIQUE INDEX `cook_open` ON `cook`(`recipe_id`) WHERE finished_at IS NULL AND abandoned_at IS NULL;
--> statement-breakpoint
CREATE INDEX `cook_recipe` ON `cook`(`recipe_id`, `finished_at`);
--> statement-breakpoint
CREATE INDEX `pantry_item_list` ON `pantry_item`(`location`, `expires_on`);
--> statement-breakpoint
CREATE INDEX `pantry_item_gtin` ON `pantry_item`(`gtin`);
--> statement-breakpoint
CREATE UNIQUE INDEX `sync_change_entity` ON `sync_change`(`entity_type`, `entity_id`);
--> statement-breakpoint
CREATE INDEX `sync_change_age` ON `sync_change`(`op`, `changed_at`);
--> statement-breakpoint
CREATE INDEX `training_set_exercise` ON `training_set`(`exercise_id`, `id`);
--> statement-breakpoint
CREATE INDEX `training_set_session` ON `training_set`(`workout_session_id`, `id`);
--> statement-breakpoint
-- Every cook so far was recorded when it was finished. When it began isn't known.
INSERT INTO `cook`(`id`, `recipe_id`, `timers`, `started_at`, `updated_at`, `finished_at`, `day`, `request_body`, `response`)
SELECT `request_id`, `recipe_id`, '[]', `created_at`, `created_at`, `created_at`, `day`, `request_body`, `response` FROM `cook_completion`;
--> statement-breakpoint
-- What a cook took is named `cook:<cook>:<line>:<batch>`, in the batch's own unit. Its change is
-- certain, and can be undone, only for a batch that was never edited: edits left no trace but the
-- version. A use by hand kept what was asked for, which may be more than there was.
INSERT INTO `pantry_event`(`request_id`, `item_id`, `kind`, `amount_milli`, `amount_unit`, `unit`, `change_milli`, `cook_id`, `created_at`)
SELECT u.`request_id`, u.`item_id`, CASE WHEN c.`id` IS NULL THEN 'used' ELSE 'cooked' END, u.`amount_milli`, u.`unit`,
	CASE WHEN c.`id` IS NULL THEN i.`unit` ELSE u.`unit` END,
	CASE WHEN c.`id` IS NOT NULL AND i.`version` - 1 = (SELECT count(*) FROM `pantry_consumption` n WHERE n.`item_id` = i.`id`) THEN -u.`item_unit_milli` END, c.`id`, u.`created_at`
FROM `pantry_consumption` u
LEFT JOIN `pantry_item` i ON i.`id` = u.`item_id`
LEFT JOIN `cook` c ON substr(u.`request_id`, 1, length(c.`id`) + 6) = 'cook:' || c.`id` || ':'
ORDER BY u.`created_at`, u.`request_id`;
--> statement-breakpoint
-- Fails, and so undoes the whole update, unless every row was copied.
CREATE TABLE `__copied` (`all_rows` INTEGER NOT NULL CHECK(`all_rows` = 1));
--> statement-breakpoint
INSERT INTO `__copied` SELECT (SELECT count(*) FROM `cook`) = (SELECT count(*) FROM `cook_completion`)
	AND (SELECT count(*) FROM `pantry_event`) = (SELECT count(*) FROM `pantry_consumption`)
	AND NOT EXISTS (SELECT 1 FROM `pantry_consumption` u WHERE NOT EXISTS (SELECT 1 FROM `pantry_event` e WHERE e.`request_id` = u.`request_id`));
--> statement-breakpoint
DROP TABLE `__copied`;
--> statement-breakpoint
DROP TABLE `pantry_consumption`;
--> statement-breakpoint
DROP TABLE `cook_completion`;