CREATE TABLE `food_day` (
	`day` TEXT PRIMARY KEY NOT NULL,
	`whole` INTEGER NOT NULL,
	`answered_at` TEXT NOT NULL,
	CONSTRAINT `food_day_day_check` CHECK(day GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]')
);
--> statement-breakpoint
CREATE TABLE `dinner` (
	`day` TEXT PRIMARY KEY NOT NULL,
	`kind` TEXT,
	`recipe_id` TEXT,
	`passed` TEXT NOT NULL,
	`updated_at` TEXT NOT NULL,
	CONSTRAINT `fk_dinner_recipe_id_recipe_id_fk` FOREIGN KEY (`recipe_id`) REFERENCES `recipe`(`id`),
	CONSTRAINT `dinner_day_check` CHECK(day GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
	CONSTRAINT `dinner_kind_check` CHECK(kind IN ('cook', 'leftovers', 'out')),
	CONSTRAINT `dinner_passed_check` CHECK(json_valid(passed)),
	CONSTRAINT `dinner_recipe` CHECK((kind IS NOT NULL AND kind <> 'out') = (recipe_id IS NOT NULL))
);
--> statement-breakpoint
CREATE TABLE `refused_dish` (
	`dish_id` TEXT PRIMARY KEY NOT NULL,
	`refused_at` TEXT NOT NULL,
	CONSTRAINT `fk_refused_dish_dish_id_dish_id_fk` FOREIGN KEY (`dish_id`) REFERENCES `dish`(`id`)
);
--> statement-breakpoint
ALTER TABLE `shopping_item` ADD `recipes` TEXT;