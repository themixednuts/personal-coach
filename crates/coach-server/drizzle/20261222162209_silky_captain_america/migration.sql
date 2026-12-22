PRAGMA foreign_keys=OFF;
--> statement-breakpoint
CREATE TABLE `__new_price_observation` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`request_id` TEXT NOT NULL UNIQUE,
	`request_body` TEXT NOT NULL,
	`pantry_item_id` TEXT,
	`source_transaction_id` TEXT,
	`canonical_ingredient_id` TEXT NOT NULL,
	`observed_on` TEXT NOT NULL,
	`price_cents` INTEGER NOT NULL,
	`package_milli` INTEGER NOT NULL,
	`package_unit` TEXT NOT NULL,
	`origin` TEXT NOT NULL,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`deleted_at` TEXT,
	CONSTRAINT `fk_price_observation_pantry_item_id_pantry_item_id_fk` FOREIGN KEY (`pantry_item_id`) REFERENCES `pantry_item`(`id`),
	CONSTRAINT `fk_price_observation_canonical_ingredient_id_canonical_ingredient_id_fk` FOREIGN KEY (`canonical_ingredient_id`) REFERENCES `canonical_ingredient`(`id`),
	CONSTRAINT `price_observation_id_check` CHECK(length(id) BETWEEN 1 AND 64),
	CONSTRAINT `price_observation_request_id_check` CHECK(length(request_id) BETWEEN 8 AND 64),
	CONSTRAINT `price_observation_source_transaction_id_check` CHECK(length(source_transaction_id) BETWEEN 1 AND 200),
	CONSTRAINT `price_observation_observed_on_check` CHECK(observed_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
	CONSTRAINT `price_observation_price_cents_check` CHECK(price_cents BETWEEN 1 AND 10000000),
	CONSTRAINT `price_observation_package_milli_check` CHECK(package_milli > 0),
	CONSTRAINT `price_observation_package_unit_check` CHECK(length(package_unit) BETWEEN 1 AND 24),
	CONSTRAINT `price_observation_origin_check` CHECK(origin IN ('pantryAdd', 'pantryItem', 'groceryTransaction')),
	CONSTRAINT `price_observation_origin` CHECK((origin = 'groceryTransaction') = (source_transaction_id IS NOT NULL) AND (origin = 'groceryTransaction') = (pantry_item_id IS NULL))
);
--> statement-breakpoint
INSERT INTO `__new_price_observation`(`id`, `request_id`, `request_body`, `pantry_item_id`, `source_transaction_id`, `canonical_ingredient_id`, `observed_on`, `price_cents`, `package_milli`, `package_unit`, `origin`, `created_at`, `deleted_at`) SELECT `id`, `request_id`, `request_body`, `pantry_item_id`, `source_transaction_id`, `canonical_ingredient_id`, `observed_on`, `price_cents`, `package_milli`, `package_unit`, `origin`, `created_at`, `deleted_at` FROM `price_observation`;
--> statement-breakpoint
DROP TABLE `price_observation`;
--> statement-breakpoint
ALTER TABLE `__new_price_observation` RENAME TO `price_observation`;
--> statement-breakpoint
PRAGMA foreign_keys=ON;
--> statement-breakpoint
CREATE INDEX `price_observation_ingredient` ON `price_observation`(`canonical_ingredient_id`, `observed_on`);
--> statement-breakpoint
CREATE UNIQUE INDEX `price_observation_item` ON `price_observation`(`pantry_item_id`) WHERE deleted_at IS NULL;