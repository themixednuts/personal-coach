CREATE TABLE `training_plan` (
	`id` INTEGER PRIMARY KEY,
	`version` INTEGER NOT NULL,
	`payload` TEXT NOT NULL,
	CONSTRAINT `training_plan_version_check` CHECK(version > 0),
	CONSTRAINT `training_plan_payload_check` CHECK(json_valid(payload)),
	CONSTRAINT `training_plan_singleton` CHECK(id = 1)
);
--> statement-breakpoint
CREATE TABLE `workout_session` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`request_id` TEXT NOT NULL UNIQUE,
	`request_body` TEXT NOT NULL,
	`version` INTEGER DEFAULT 1 NOT NULL,
	`title` TEXT NOT NULL,
	`workout` TEXT NOT NULL,
	`context` TEXT NOT NULL,
	`started_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`finished_at` TEXT,
	CONSTRAINT `workout_session_version_check` CHECK(version >= 1),
	CONSTRAINT `workout_session_title_check` CHECK(length(title) BETWEEN 1 AND 200),
	CONSTRAINT `workout_session_workout_check` CHECK(json_valid(workout)),
	CONSTRAINT `workout_session_context_check` CHECK(json_valid(context))
);
--> statement-breakpoint
CREATE TABLE `training_set` (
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
	CONSTRAINT `fk_training_set_workout_session_id_workout_session_id_fk` FOREIGN KEY (`workout_session_id`) REFERENCES `workout_session`(`id`),
	CONSTRAINT `training_set_reps_check` CHECK(reps BETWEEN 1 AND 1000),
	CONSTRAINT `training_set_duration_sec_check` CHECK(duration_sec BETWEEN 1 AND 3600),
	CONSTRAINT `training_set_load_tenths_lb_check` CHECK(load_tenths_lb BETWEEN 0 AND 15000),
	CONSTRAINT `training_set_rpe_tenths_check` CHECK(rpe_tenths BETWEEN 10 AND 100 AND rpe_tenths % 5 = 0),
	CONSTRAINT `training_set_effort` CHECK((reps IS NULL) <> (duration_sec IS NULL))
);
--> statement-breakpoint
CREATE TABLE `personal_goal` (
	`id` INTEGER PRIMARY KEY,
	`version` INTEGER NOT NULL,
	`payload` TEXT NOT NULL,
	CONSTRAINT `personal_goal_singleton` CHECK(id = 1)
);
--> statement-breakpoint
CREATE TABLE `food_log` (
	`id` INTEGER PRIMARY KEY AUTOINCREMENT,
	`request_id` TEXT NOT NULL UNIQUE,
	`day` TEXT NOT NULL,
	`payload` TEXT NOT NULL
);
--> statement-breakpoint
CREATE TABLE `budget_connection` (
	`id` INTEGER PRIMARY KEY,
	`base_url` TEXT NOT NULL,
	`token_endpoint` TEXT NOT NULL,
	`client_id` TEXT NOT NULL,
	`scope` TEXT NOT NULL,
	`access_token_sealed` TEXT NOT NULL,
	`refresh_token_sealed` TEXT NOT NULL,
	`access_expires_at` TEXT NOT NULL,
	`token_generation` INTEGER DEFAULT 0 NOT NULL,
	`reauth_required` INTEGER DEFAULT 0 NOT NULL,
	`budget_id` TEXT,
	`user_id` TEXT,
	`grocery_category_ids` TEXT NOT NULL,
	`connected_at` TEXT NOT NULL,
	`updated_at` TEXT NOT NULL,
	CONSTRAINT `budget_connection_base_url_check` CHECK(length(base_url) BETWEEN 8 AND 300),
	CONSTRAINT `budget_connection_token_endpoint_check` CHECK(length(token_endpoint) BETWEEN 8 AND 400),
	CONSTRAINT `budget_connection_client_id_check` CHECK(length(client_id) BETWEEN 1 AND 200),
	CONSTRAINT `budget_connection_budget_id_check` CHECK(length(budget_id) BETWEEN 1 AND 200),
	CONSTRAINT `budget_connection_user_id_check` CHECK(length(user_id) BETWEEN 1 AND 200),
	CONSTRAINT `budget_connection_grocery_category_ids_check` CHECK(json_valid(grocery_category_ids)),
	CONSTRAINT `budget_connection_singleton` CHECK(id = 1)
);
--> statement-breakpoint
CREATE TABLE `budget_oauth_client` (
	`base_url` TEXT NOT NULL,
	`redirect_uri` TEXT NOT NULL,
	`client_id` TEXT NOT NULL,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `budget_oauth_client_pk` PRIMARY KEY(`base_url`, `redirect_uri`),
	CONSTRAINT `budget_oauth_client_client_id_check` CHECK(length(client_id) BETWEEN 1 AND 200)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `budget_auth_request` (
	`state` TEXT PRIMARY KEY NOT NULL,
	`verifier_sealed` TEXT NOT NULL,
	`base_url` TEXT NOT NULL,
	`token_endpoint` TEXT NOT NULL,
	`client_id` TEXT NOT NULL,
	`redirect_uri` TEXT NOT NULL,
	`scope` TEXT NOT NULL,
	`expires_at` TEXT NOT NULL,
	CONSTRAINT `budget_auth_request_state_check` CHECK(length(state) BETWEEN 32 AND 64)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `budget_outbox` (
	`seq` INTEGER PRIMARY KEY AUTOINCREMENT,
	`id` TEXT NOT NULL UNIQUE,
	`idempotency_key` TEXT NOT NULL UNIQUE,
	`request_hash` TEXT NOT NULL,
	`method` TEXT NOT NULL,
	`path` TEXT NOT NULL,
	`budget_id` TEXT,
	`user_id` TEXT,
	`if_match` TEXT,
	`sent_if_match` TEXT,
	`body` TEXT NOT NULL,
	`sent_body` TEXT,
	`state` TEXT NOT NULL,
	`cash` INTEGER DEFAULT 0 NOT NULL,
	`outcome_unknown` INTEGER DEFAULT 0 NOT NULL,
	`attempts` INTEGER DEFAULT 0 NOT NULL,
	`last_attempt_at` TEXT,
	`last_error` TEXT,
	`status_code` INTEGER,
	`problem` TEXT,
	`receipt` TEXT,
	`budget_revision` INTEGER,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`applied_at` TEXT,
	`deleted_at` TEXT,
	CONSTRAINT `budget_outbox_id_check` CHECK(length(id) BETWEEN 1 AND 64),
	CONSTRAINT `budget_outbox_idempotency_key_check` CHECK(length(idempotency_key) BETWEEN 8 AND 200),
	CONSTRAINT `budget_outbox_method_check` CHECK(method IN ('POST', 'PUT', 'PATCH', 'DELETE')),
	CONSTRAINT `budget_outbox_path_check` CHECK(length(path) BETWEEN 1 AND 600),
	CONSTRAINT `budget_outbox_budget_id_check` CHECK(length(budget_id) BETWEEN 1 AND 200),
	CONSTRAINT `budget_outbox_user_id_check` CHECK(length(user_id) BETWEEN 1 AND 200),
	CONSTRAINT `budget_outbox_state_check` CHECK(state IN ('needsDetails', 'waiting', 'applied', 'review', 'rejected')),
	CONSTRAINT `budget_outbox_budget_revision_check` CHECK(budget_revision > 0)
);
--> statement-breakpoint
CREATE TABLE `grocery_skip` (
	`transaction_id` TEXT PRIMARY KEY NOT NULL,
	`skipped_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `grocery_skip_transaction_id_check` CHECK(length(transaction_id) BETWEEN 1 AND 200)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `progress_media` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`request_id` TEXT NOT NULL UNIQUE,
	`kind` TEXT NOT NULL,
	`sha256` TEXT NOT NULL,
	`mime` TEXT NOT NULL,
	`bytes` INTEGER NOT NULL,
	`taken_on` TEXT,
	`label` TEXT,
	`duration_ms` INTEGER,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`deleted_at` TEXT,
	CONSTRAINT `progress_media_kind_check` CHECK(kind IN ('photo', 'clip')),
	CONSTRAINT `progress_media_sha256_check` CHECK(length(sha256) = 64),
	CONSTRAINT `progress_media_bytes_check` CHECK(bytes > 0),
	CONSTRAINT `progress_media_taken_on_check` CHECK(taken_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
	CONSTRAINT `progress_media_label_check` CHECK(length(label) BETWEEN 1 AND 120),
	CONSTRAINT `progress_media_duration_ms_check` CHECK(duration_ms >= 0)
);
--> statement-breakpoint
CREATE TABLE `food_product` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`gtin` TEXT UNIQUE,
	`request_id` TEXT UNIQUE,
	`source` TEXT NOT NULL,
	`name` TEXT,
	`payload` TEXT NOT NULL,
	`fetched_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `food_product_gtin_check` CHECK(length(gtin) = 14 AND gtin NOT GLOB '*[^0-9]*'),
	CONSTRAINT `food_product_source_check` CHECK(source IN ('usda', 'openFoodFacts', 'user')),
	CONSTRAINT `food_product_owner_request` CHECK((source = 'user') = (request_id IS NOT NULL))
);
--> statement-breakpoint
CREATE TABLE `food_barcode_miss` (
	`gtin` TEXT PRIMARY KEY NOT NULL,
	`checked_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `food_barcode_miss_gtin_check` CHECK(length(gtin) = 14 AND gtin NOT GLOB '*[^0-9]*')
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `pantry_item` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`request_id` TEXT NOT NULL UNIQUE,
	`request_body` TEXT NOT NULL,
	`product_id` TEXT,
	`gtin` TEXT,
	`name` TEXT NOT NULL,
	`quantity_milli` INTEGER NOT NULL,
	`unit` TEXT NOT NULL,
	`location` TEXT NOT NULL,
	`expires_on` TEXT,
	`added_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`deleted_at` TEXT,
	`version` INTEGER DEFAULT 1 NOT NULL,
	CONSTRAINT `fk_pantry_item_product_id_food_product_id_fk` FOREIGN KEY (`product_id`) REFERENCES `food_product`(`id`),
	CONSTRAINT `pantry_item_gtin_check` CHECK(length(gtin) = 14 AND gtin NOT GLOB '*[^0-9]*'),
	CONSTRAINT `pantry_item_name_check` CHECK(length(name) BETWEEN 1 AND 120),
	CONSTRAINT `pantry_item_quantity_milli_check` CHECK(quantity_milli >= 0),
	CONSTRAINT `pantry_item_unit_check` CHECK(length(unit) BETWEEN 1 AND 24),
	CONSTRAINT `pantry_item_location_check` CHECK(location IN ('pantry', 'fridge', 'freezer')),
	CONSTRAINT `pantry_item_expires_on_check` CHECK(expires_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
	CONSTRAINT `pantry_item_version_check` CHECK(version >= 1)
);
--> statement-breakpoint
CREATE TABLE `pantry_consumption` (
	`request_id` TEXT PRIMARY KEY NOT NULL,
	`item_id` TEXT NOT NULL,
	`amount_milli` INTEGER NOT NULL,
	`unit` TEXT NOT NULL,
	`item_unit_milli` INTEGER NOT NULL,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `fk_pantry_consumption_item_id_pantry_item_id_fk` FOREIGN KEY (`item_id`) REFERENCES `pantry_item`(`id`),
	CONSTRAINT `pantry_consumption_amount_milli_check` CHECK(amount_milli > 0),
	CONSTRAINT `pantry_consumption_item_unit_milli_check` CHECK(item_unit_milli >= 0)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `career_lead` (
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
	`sample` INTEGER DEFAULT 0 NOT NULL,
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
	CONSTRAINT `career_lead_request` CHECK((request_id IS NULL) = (request_body IS NULL) AND (request_id IS NOT NULL OR sample = 1))
);
--> statement-breakpoint
CREATE TABLE `career_log` (
	`id` INTEGER PRIMARY KEY AUTOINCREMENT,
	`lead_id` TEXT NOT NULL,
	`request_id` TEXT UNIQUE,
	`at` TEXT NOT NULL,
	`text` TEXT NOT NULL,
	CONSTRAINT `fk_career_log_lead_id_career_lead_id_fk` FOREIGN KEY (`lead_id`) REFERENCES `career_lead`(`id`),
	CONSTRAINT `career_log_text_check` CHECK(length(text) BETWEEN 1 AND 1000)
);
--> statement-breakpoint
CREATE TABLE `app_preferences` (
	`id` INTEGER PRIMARY KEY,
	`version` INTEGER NOT NULL,
	`tab_order` TEXT NOT NULL,
	`pantry_staples` TEXT NOT NULL,
	`voice` TEXT NOT NULL,
	CONSTRAINT `app_preferences_version_check` CHECK(version >= 1),
	CONSTRAINT `app_preferences_singleton` CHECK(id = 1)
);
--> statement-breakpoint
CREATE TABLE `canonical_ingredient` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`name_key` TEXT NOT NULL,
	`compact_key` TEXT NOT NULL UNIQUE,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `canonical_ingredient_id_check` CHECK(length(id) BETWEEN 1 AND 200 AND id NOT GLOB '*[^a-z0-9-]*'),
	CONSTRAINT `canonical_ingredient_name_key_check` CHECK(length(name_key) BETWEEN 1 AND 200),
	CONSTRAINT `canonical_ingredient_compact_key_check` CHECK(length(compact_key) BETWEEN 1 AND 200)
);
--> statement-breakpoint
CREATE TABLE `fdc_food` (
	`fdc_id` INTEGER PRIMARY KEY,
	`source_id` TEXT NOT NULL,
	`description` TEXT NOT NULL,
	`category` TEXT,
	`name_key` TEXT NOT NULL,
	`head_key` TEXT NOT NULL,
	`qualifiers` TEXT NOT NULL,
	`retired` INTEGER DEFAULT 0 NOT NULL,
	CONSTRAINT `fk_fdc_food_source_id_data_source_id_fk` FOREIGN KEY (`source_id`) REFERENCES `data_source`(`id`),
	CONSTRAINT `fdc_food_source_id_check` CHECK(source_id IN ('fdcFoundation', 'fdcSrLegacy')),
	CONSTRAINT `fdc_food_description_check` CHECK(length(description) BETWEEN 1 AND 400),
	CONSTRAINT `fdc_food_category_check` CHECK(length(category) BETWEEN 1 AND 200)
);
--> statement-breakpoint
CREATE TABLE `fdc_food_key` (
	`key` TEXT NOT NULL,
	`fdc_id` INTEGER NOT NULL,
	CONSTRAINT `fdc_food_key_pk` PRIMARY KEY(`key`, `fdc_id`),
	CONSTRAINT `fk_fdc_food_key_fdc_id_fdc_food_fdc_id_fk` FOREIGN KEY (`fdc_id`) REFERENCES `fdc_food`(`fdc_id`) ON DELETE CASCADE,
	CONSTRAINT `fdc_food_key_key_check` CHECK(length(key) BETWEEN 1 AND 400)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `fdc_nutrient` (
	`fdc_id` INTEGER NOT NULL,
	`nutrient_id` INTEGER NOT NULL,
	`amount` REAL NOT NULL,
	CONSTRAINT `fdc_nutrient_pk` PRIMARY KEY(`fdc_id`, `nutrient_id`),
	CONSTRAINT `fk_fdc_nutrient_fdc_id_fdc_food_fdc_id_fk` FOREIGN KEY (`fdc_id`) REFERENCES `fdc_food`(`fdc_id`) ON DELETE CASCADE,
	CONSTRAINT `fdc_nutrient_nutrient_id_check` CHECK(nutrient_id IN (1003, 1004, 1005, 1008, 1050, 1063, 1079, 1093, 1258, 2000, 2033, 2047, 2048)),
	CONSTRAINT `fdc_nutrient_amount_check` CHECK(amount >= 0)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `fdc_portion` (
	`id` INTEGER PRIMARY KEY,
	`fdc_id` INTEGER NOT NULL,
	`sequence` INTEGER DEFAULT 0 NOT NULL,
	`amount` REAL NOT NULL,
	`measure_unit` TEXT NOT NULL,
	`modifier` TEXT,
	`gram_weight` REAL NOT NULL,
	`unit` TEXT,
	`descriptor` TEXT,
	`kind` TEXT NOT NULL,
	CONSTRAINT `fk_fdc_portion_fdc_id_fdc_food_fdc_id_fk` FOREIGN KEY (`fdc_id`) REFERENCES `fdc_food`(`fdc_id`) ON DELETE CASCADE,
	CONSTRAINT `fdc_portion_amount_check` CHECK(amount > 0),
	CONSTRAINT `fdc_portion_gram_weight_check` CHECK(gram_weight > 0),
	CONSTRAINT `fdc_portion_kind_check` CHECK(kind IN ('mass', 'volume', 'count', 'reference'))
);
--> statement-breakpoint
CREATE TABLE `ingredient_fdc_map` (
	`canonical_ingredient_id` TEXT PRIMARY KEY NOT NULL,
	`fdc_id` INTEGER NOT NULL,
	`origin` TEXT NOT NULL,
	`decided_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `fk_ingredient_fdc_map_canonical_ingredient_id_canonical_ingredient_id_fk` FOREIGN KEY (`canonical_ingredient_id`) REFERENCES `canonical_ingredient`(`id`) ON DELETE CASCADE,
	CONSTRAINT `fk_ingredient_fdc_map_fdc_id_fdc_food_fdc_id_fk` FOREIGN KEY (`fdc_id`) REFERENCES `fdc_food`(`fdc_id`),
	CONSTRAINT `ingredient_fdc_map_origin_check` CHECK(origin IN ('auto', 'owner'))
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `ingredient_fdc_rejection` (
	`canonical_ingredient_id` TEXT NOT NULL,
	`fdc_id` INTEGER NOT NULL,
	`decided_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `ingredient_fdc_rejection_pk` PRIMARY KEY(`canonical_ingredient_id`, `fdc_id`),
	CONSTRAINT `fk_ingredient_fdc_rejection_canonical_ingredient_id_canonical_ingredient_id_fk` FOREIGN KEY (`canonical_ingredient_id`) REFERENCES `canonical_ingredient`(`id`) ON DELETE CASCADE,
	CONSTRAINT `fk_ingredient_fdc_rejection_fdc_id_fdc_food_fdc_id_fk` FOREIGN KEY (`fdc_id`) REFERENCES `fdc_food`(`fdc_id`)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `price_observation` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`request_id` TEXT NOT NULL UNIQUE,
	`request_body` TEXT NOT NULL,
	`pantry_item_id` TEXT UNIQUE,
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
CREATE TABLE `dish` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`name` TEXT NOT NULL,
	`name_key` TEXT NOT NULL,
	`disambiguator` TEXT DEFAULT '' NOT NULL,
	`cuisine` TEXT,
	`primary_course` TEXT,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`deleted_at` TEXT,
	`version` INTEGER DEFAULT 1 NOT NULL,
	CONSTRAINT `dish_id_check` CHECK(length(id) BETWEEN 1 AND 120),
	CONSTRAINT `dish_name_check` CHECK(length(name) BETWEEN 1 AND 200),
	CONSTRAINT `dish_name_key_check` CHECK(length(name_key) BETWEEN 1 AND 200),
	CONSTRAINT `dish_disambiguator_check` CHECK(length(disambiguator) <= 80),
	CONSTRAINT `dish_cuisine_check` CHECK(cuisine IN ('dominican', 'mexican', 'italian', 'chinese', 'japanese', 'korean', 'indian', 'thai', 'vietnamese', 'mediterranean', 'middleEastern', 'american', 'french', 'caribbean')),
	CONSTRAINT `dish_primary_course_check` CHECK(primary_course IN ('main', 'side', 'dessert', 'breakfast', 'snack', 'drink', 'other')),
	CONSTRAINT `dish_version_check` CHECK(version >= 1)
);
--> statement-breakpoint
CREATE TABLE `dish_alias` (
	`key` TEXT PRIMARY KEY NOT NULL,
	`dish_id` TEXT NOT NULL,
	`origin` TEXT NOT NULL,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `fk_dish_alias_dish_id_dish_id_fk` FOREIGN KEY (`dish_id`) REFERENCES `dish`(`id`) ON DELETE CASCADE,
	CONSTRAINT `dish_alias_key_check` CHECK(length(key) BETWEEN 1 AND 200),
	CONSTRAINT `dish_alias_origin_check` CHECK(origin IN ('merge', 'owner'))
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `dish_merge_decision` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`dish_a_id` TEXT NOT NULL,
	`dish_b_id` TEXT NOT NULL,
	`status` TEXT DEFAULT 'pending' NOT NULL,
	`reason` TEXT NOT NULL,
	`shared_core_count` INTEGER NOT NULL,
	`total_core_count` INTEGER NOT NULL,
	`name_match` INTEGER DEFAULT 0 NOT NULL,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`decided_at` TEXT,
	`version` INTEGER DEFAULT 1 NOT NULL,
	CONSTRAINT `fk_dish_merge_decision_dish_a_id_dish_id_fk` FOREIGN KEY (`dish_a_id`) REFERENCES `dish`(`id`) ON DELETE CASCADE,
	CONSTRAINT `fk_dish_merge_decision_dish_b_id_dish_id_fk` FOREIGN KEY (`dish_b_id`) REFERENCES `dish`(`id`) ON DELETE CASCADE,
	CONSTRAINT `dish_merge_decision_id_check` CHECK(length(id) BETWEEN 1 AND 120),
	CONSTRAINT `dish_merge_decision_status_check` CHECK(status IN ('pending', 'accepted', 'rejected')),
	CONSTRAINT `dish_merge_decision_reason_check` CHECK(length(reason) BETWEEN 1 AND 300),
	CONSTRAINT `dish_merge_decision_shared_core_count_check` CHECK(shared_core_count >= 0),
	CONSTRAINT `dish_merge_decision_total_core_count_check` CHECK(total_core_count >= 0),
	CONSTRAINT `dish_merge_decision_version_check` CHECK(version >= 1),
	CONSTRAINT `dish_merge_order` CHECK(dish_a_id < dish_b_id),
	CONSTRAINT `dish_merge_decided` CHECK((status = 'pending') = (decided_at IS NULL))
);
--> statement-breakpoint
CREATE TABLE `recipe` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`dish_id` TEXT NOT NULL,
	`derived_from_recipe_id` TEXT,
	`label` TEXT,
	`name` TEXT NOT NULL,
	`description` TEXT,
	`image_source_url` TEXT,
	`image_path` TEXT,
	`video_url` TEXT,
	`servings` INTEGER,
	`servings_owner` INTEGER,
	`yield_text` TEXT,
	`serving_size` TEXT,
	`total_minutes` INTEGER,
	`prep_minutes` INTEGER,
	`cook_minutes` INTEGER,
	`category` TEXT,
	`course` TEXT,
	`area` TEXT,
	`cuisine` TEXT,
	`tags` TEXT NOT NULL,
	`declared_nutrition` TEXT,
	`search_text` TEXT NOT NULL,
	`content_fingerprint` TEXT NOT NULL UNIQUE,
	`private` INTEGER DEFAULT 0 NOT NULL,
	`sample` INTEGER DEFAULT 0 NOT NULL,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`deleted_at` TEXT,
	`version` INTEGER DEFAULT 1 NOT NULL,
	CONSTRAINT `fk_recipe_dish_id_dish_id_fk` FOREIGN KEY (`dish_id`) REFERENCES `dish`(`id`),
	CONSTRAINT `fk_recipe_derived_from_recipe_id_recipe_id_fk` FOREIGN KEY (`derived_from_recipe_id`) REFERENCES `recipe`(`id`),
	CONSTRAINT `recipe_id_check` CHECK(length(id) BETWEEN 1 AND 120),
	CONSTRAINT `recipe_label_check` CHECK(length(label) BETWEEN 1 AND 120),
	CONSTRAINT `recipe_name_check` CHECK(length(name) BETWEEN 1 AND 200),
	CONSTRAINT `recipe_description_check` CHECK(length(description) BETWEEN 1 AND 2000),
	CONSTRAINT `recipe_image_path_check` CHECK(image_path NOT LIKE '%/%' AND image_path NOT LIKE '%\%'),
	CONSTRAINT `recipe_servings_check` CHECK(servings BETWEEN 1 AND 1000),
	CONSTRAINT `recipe_servings_owner_check` CHECK(servings_owner BETWEEN 1 AND 1000),
	CONSTRAINT `recipe_yield_text_check` CHECK(length(yield_text) BETWEEN 1 AND 120),
	CONSTRAINT `recipe_serving_size_check` CHECK(length(serving_size) BETWEEN 1 AND 120),
	CONSTRAINT `recipe_total_minutes_check` CHECK(total_minutes >= 0),
	CONSTRAINT `recipe_prep_minutes_check` CHECK(prep_minutes >= 0),
	CONSTRAINT `recipe_cook_minutes_check` CHECK(cook_minutes >= 0),
	CONSTRAINT `recipe_category_check` CHECK(length(category) BETWEEN 1 AND 60),
	CONSTRAINT `recipe_course_check` CHECK(course IN ('main', 'side', 'dessert', 'breakfast', 'snack', 'drink', 'other')),
	CONSTRAINT `recipe_area_check` CHECK(length(area) BETWEEN 1 AND 60),
	CONSTRAINT `recipe_cuisine_check` CHECK(cuisine IN ('dominican', 'mexican', 'italian', 'chinese', 'japanese', 'korean', 'indian', 'thai', 'vietnamese', 'mediterranean', 'middleEastern', 'american', 'french', 'caribbean')),
	CONSTRAINT `recipe_content_fingerprint_check` CHECK(length(content_fingerprint) = 64),
	CONSTRAINT `recipe_version_check` CHECK(version >= 1)
);
--> statement-breakpoint
CREATE TABLE `recipe_source` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`recipe_id` TEXT NOT NULL,
	`source_id` TEXT NOT NULL,
	`source_key` TEXT NOT NULL,
	`canonical_url` TEXT UNIQUE,
	`raw_url` TEXT,
	`source_name` TEXT,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `fk_recipe_source_recipe_id_recipe_id_fk` FOREIGN KEY (`recipe_id`) REFERENCES `recipe`(`id`) ON DELETE CASCADE,
	CONSTRAINT `recipe_source_id_check` CHECK(length(id) BETWEEN 1 AND 120),
	CONSTRAINT `recipe_source_source_id_check` CHECK(source_id IN ('coach', 'import', 'owner', 'themealdb', 'myplate')),
	CONSTRAINT `recipe_source_source_key_check` CHECK(length(source_key) BETWEEN 1 AND 200),
	CONSTRAINT `recipe_source_source_name_check` CHECK(length(source_name) BETWEEN 1 AND 200)
);
--> statement-breakpoint
CREATE TABLE `recipe_import_receipt` (
	`request_id` TEXT PRIMARY KEY NOT NULL,
	`request_body` TEXT NOT NULL,
	`recipe_id` TEXT NOT NULL,
	`outcome` TEXT NOT NULL,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `fk_recipe_import_receipt_recipe_id_recipe_id_fk` FOREIGN KEY (`recipe_id`) REFERENCES `recipe`(`id`) ON DELETE CASCADE,
	CONSTRAINT `recipe_import_receipt_request_id_check` CHECK(length(request_id) BETWEEN 8 AND 64),
	CONSTRAINT `recipe_import_receipt_outcome_check` CHECK(outcome IN ('created', 'existingSource', 'matchedContent'))
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `recipe_ingredient` (
	`id` INTEGER PRIMARY KEY AUTOINCREMENT,
	`recipe_id` TEXT NOT NULL,
	`position` INTEGER NOT NULL,
	`section` TEXT,
	`line` TEXT NOT NULL,
	`quantity_milli` INTEGER,
	`quantity_max_milli` INTEGER,
	`unit` TEXT,
	`item` TEXT,
	`note` TEXT,
	`usage` TEXT DEFAULT 'needed' NOT NULL,
	`name_key` TEXT,
	`guide_key` TEXT,
	`canonical_ingredient_id` TEXT,
	CONSTRAINT `fk_recipe_ingredient_recipe_id_recipe_id_fk` FOREIGN KEY (`recipe_id`) REFERENCES `recipe`(`id`) ON DELETE CASCADE,
	CONSTRAINT `fk_recipe_ingredient_canonical_ingredient_id_canonical_ingredient_id_fk` FOREIGN KEY (`canonical_ingredient_id`) REFERENCES `canonical_ingredient`(`id`),
	CONSTRAINT `recipe_ingredient_position_check` CHECK(position BETWEEN 0 AND 199),
	CONSTRAINT `recipe_ingredient_section_check` CHECK(length(section) BETWEEN 1 AND 120),
	CONSTRAINT `recipe_ingredient_line_check` CHECK(length(line) BETWEEN 1 AND 500),
	CONSTRAINT `recipe_ingredient_quantity_milli_check` CHECK(quantity_milli >= 0),
	CONSTRAINT `recipe_ingredient_unit_check` CHECK(length(unit) BETWEEN 1 AND 24),
	CONSTRAINT `recipe_ingredient_item_check` CHECK(length(item) BETWEEN 1 AND 200),
	CONSTRAINT `recipe_ingredient_note_check` CHECK(length(note) BETWEEN 1 AND 300),
	CONSTRAINT `recipe_ingredient_usage_check` CHECK(usage IN ('needed', 'toTaste', 'optional', 'garnish')),
	CONSTRAINT `recipe_ingredient_range` CHECK(quantity_max_milli IS NULL OR (quantity_milli IS NOT NULL AND quantity_max_milli > quantity_milli))
);
--> statement-breakpoint
CREATE TABLE `recipe_step` (
	`recipe_id` TEXT NOT NULL,
	`position` INTEGER NOT NULL,
	`text` TEXT NOT NULL,
	`section` TEXT,
	`minutes` INTEGER,
	`cue` TEXT,
	CONSTRAINT `recipe_step_pk` PRIMARY KEY(`recipe_id`, `position`),
	CONSTRAINT `fk_recipe_step_recipe_id_recipe_id_fk` FOREIGN KEY (`recipe_id`) REFERENCES `recipe`(`id`) ON DELETE CASCADE,
	CONSTRAINT `recipe_step_position_check` CHECK(position BETWEEN 0 AND 199),
	CONSTRAINT `recipe_step_text_check` CHECK(length(text) BETWEEN 1 AND 4000),
	CONSTRAINT `recipe_step_section_check` CHECK(length(section) BETWEEN 1 AND 120),
	CONSTRAINT `recipe_step_minutes_check` CHECK(minutes BETWEEN 1 AND 86400),
	CONSTRAINT `recipe_step_cue_check` CHECK(length(cue) BETWEEN 1 AND 500)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `data_source` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`kind` TEXT NOT NULL,
	`name` TEXT NOT NULL,
	`credit` TEXT NOT NULL,
	`credit_url` TEXT,
	`license` TEXT NOT NULL,
	`enabled` INTEGER NOT NULL,
	`release` TEXT,
	`status` TEXT DEFAULT 'never' NOT NULL,
	`phase` TEXT,
	`done` INTEGER DEFAULT 0 NOT NULL,
	`total` INTEGER,
	`error` TEXT,
	`started_at` TEXT,
	`finished_at` TEXT,
	`last_success_at` TEXT,
	`item_count` INTEGER DEFAULT 0 NOT NULL,
	`version` INTEGER DEFAULT 1 NOT NULL,
	CONSTRAINT `data_source_id_check` CHECK(id IN ('coach', 'import', 'owner', 'themealdb', 'myplate', 'fdcFoundation', 'fdcSrLegacy')),
	CONSTRAINT `data_source_kind_check` CHECK(kind IN ('recipes', 'foods')),
	CONSTRAINT `data_source_name_check` CHECK(length(name) BETWEEN 1 AND 80),
	CONSTRAINT `data_source_credit_check` CHECK(length(credit) BETWEEN 1 AND 300),
	CONSTRAINT `data_source_license_check` CHECK(length(license) BETWEEN 1 AND 120),
	CONSTRAINT `data_source_status_check` CHECK(status IN ('never', 'running', 'succeeded', 'failed', 'interrupted')),
	CONSTRAINT `data_source_phase_check` CHECK(phase IN ('download', 'recipes', 'images', 'foods', 'match', 'nutrition')),
	CONSTRAINT `data_source_error_check` CHECK(length(error) BETWEEN 1 AND 500),
	CONSTRAINT `data_source_item_count_check` CHECK(item_count >= 0),
	CONSTRAINT `data_source_version_check` CHECK(version >= 1),
	CONSTRAINT `data_source_progress` CHECK(done >= 0 AND (total IS NULL OR total >= 0))
);
--> statement-breakpoint
CREATE TABLE `library_sync_prefix` (
	`source_id` TEXT NOT NULL,
	`prefix` TEXT NOT NULL,
	`discovered_count` INTEGER NOT NULL,
	`completed_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `library_sync_prefix_pk` PRIMARY KEY(`source_id`, `prefix`),
	CONSTRAINT `fk_library_sync_prefix_source_id_data_source_id_fk` FOREIGN KEY (`source_id`) REFERENCES `data_source`(`id`) ON DELETE CASCADE,
	CONSTRAINT `library_sync_prefix_prefix_check` CHECK(length(prefix) BETWEEN 1 AND 300),
	CONSTRAINT `library_sync_prefix_discovered_count_check` CHECK(discovered_count >= 0)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `library_sync_item` (
	`seq` INTEGER PRIMARY KEY AUTOINCREMENT,
	`source_id` TEXT NOT NULL,
	`canonical_url` TEXT NOT NULL,
	`original_url` TEXT NOT NULL,
	`capture_timestamp` TEXT NOT NULL,
	`status` TEXT DEFAULT 'pending' NOT NULL,
	`recipe_id` TEXT,
	`attempts` INTEGER DEFAULT 0 NOT NULL,
	`last_error` TEXT,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `fk_library_sync_item_source_id_data_source_id_fk` FOREIGN KEY (`source_id`) REFERENCES `data_source`(`id`) ON DELETE CASCADE,
	CONSTRAINT `fk_library_sync_item_recipe_id_recipe_id_fk` FOREIGN KEY (`recipe_id`) REFERENCES `recipe`(`id`),
	CONSTRAINT `library_sync_item_canonical_url_check` CHECK(length(canonical_url) BETWEEN 1 AND 1000),
	CONSTRAINT `library_sync_item_original_url_check` CHECK(length(original_url) BETWEEN 1 AND 1000),
	CONSTRAINT `library_sync_item_capture_timestamp_check` CHECK(length(capture_timestamp) BETWEEN 8 AND 20),
	CONSTRAINT `library_sync_item_status_check` CHECK(status IN ('pending', 'ingested', 'skipped', 'failed')),
	CONSTRAINT `library_sync_item_attempts_check` CHECK(attempts >= 0),
	CONSTRAINT `library_sync_item_last_error_check` CHECK(length(last_error) BETWEEN 1 AND 500)
);
--> statement-breakpoint
CREATE TABLE `body_weight` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`request_id` TEXT UNIQUE,
	`request_body` TEXT,
	`weight_tenths_lb` INTEGER NOT NULL,
	`measured_at` TEXT NOT NULL,
	`source` TEXT NOT NULL,
	`external_id` TEXT UNIQUE,
	`device_name` TEXT,
	`note` TEXT,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`deleted_at` TEXT,
	`version` INTEGER DEFAULT 1 NOT NULL,
	CONSTRAINT `body_weight_id_check` CHECK(length(id) BETWEEN 1 AND 64),
	CONSTRAINT `body_weight_weight_tenths_lb_check` CHECK(weight_tenths_lb BETWEEN 10 AND 15000),
	CONSTRAINT `body_weight_source_check` CHECK(source IN ('manual', 'appleHealth')),
	CONSTRAINT `body_weight_external_id_check` CHECK(length(external_id) BETWEEN 1 AND 128),
	CONSTRAINT `body_weight_device_name_check` CHECK(length(device_name) BETWEEN 1 AND 120),
	CONSTRAINT `body_weight_note_check` CHECK(length(note) BETWEEN 1 AND 500),
	CONSTRAINT `body_weight_version_check` CHECK(version >= 1),
	CONSTRAINT `body_weight_request` CHECK((request_id IS NULL) = (request_body IS NULL))
);
--> statement-breakpoint
CREATE TABLE `health_device_status` (
	`device_id` TEXT PRIMARY KEY NOT NULL,
	`device_name` TEXT NOT NULL,
	`linked` INTEGER DEFAULT 0 NOT NULL,
	`read_prefs` TEXT NOT NULL,
	`write_prefs` TEXT NOT NULL,
	`records_prefs` TEXT NOT NULL,
	`last_synced_at` TEXT,
	`updated_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	`version` INTEGER DEFAULT 1 NOT NULL,
	CONSTRAINT `health_device_status_device_id_check` CHECK(length(device_id) BETWEEN 1 AND 120),
	CONSTRAINT `health_device_status_device_name_check` CHECK(length(device_name) BETWEEN 1 AND 120),
	CONSTRAINT `health_device_status_version_check` CHECK(version >= 1)
);
--> statement-breakpoint
CREATE TABLE `health_workout` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`external_id` TEXT NOT NULL UNIQUE,
	`activity` TEXT NOT NULL,
	`started_at` TEXT NOT NULL,
	`ended_at` TEXT NOT NULL,
	`active_kcal` INTEGER,
	`avg_bpm` INTEGER,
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
	CONSTRAINT `health_workout_distance_m_check` CHECK(distance_m > 0),
	CONSTRAINT `health_workout_source_name_check` CHECK(length(source_name) BETWEEN 1 AND 120),
	CONSTRAINT `health_workout_span` CHECK(ended_at > started_at)
);
--> statement-breakpoint
CREATE TABLE `health_receipt` (
	`kind` TEXT PRIMARY KEY NOT NULL,
	`received_at` TEXT NOT NULL,
	`sender` TEXT,
	`answer` TEXT NOT NULL,
	`problem` TEXT,
	`problem_at` TEXT,
	CONSTRAINT `health_receipt_kind_check` CHECK(kind IN ('weight', 'workout'))
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `schedule_block_done` (
	`block_id` TEXT PRIMARY KEY NOT NULL,
	`done_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `schedule_block_done_block_id_check` CHECK(length(block_id) BETWEEN 1 AND 200)
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `cook_completion` (
	`request_id` TEXT PRIMARY KEY NOT NULL,
	`request_body` TEXT NOT NULL,
	`recipe_id` TEXT NOT NULL,
	`day` TEXT NOT NULL,
	`response` TEXT NOT NULL,
	`created_at` TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) NOT NULL,
	CONSTRAINT `fk_cook_completion_recipe_id_recipe_id_fk` FOREIGN KEY (`recipe_id`) REFERENCES `recipe`(`id`),
	CONSTRAINT `cook_completion_request_id_check` CHECK(length(request_id) BETWEEN 8 AND 64),
	CONSTRAINT `cook_completion_day_check` CHECK(day GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]')
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `pairing_code` (
	`id` INTEGER PRIMARY KEY,
	`code_hash` TEXT NOT NULL,
	`failed_attempts` INTEGER DEFAULT 0 NOT NULL,
	`created_at` TEXT NOT NULL,
	`expires_at` TEXT NOT NULL,
	CONSTRAINT `pairing_code_code_hash_check` CHECK(length(code_hash) = 64),
	CONSTRAINT `pairing_code_failed_attempts_check` CHECK(failed_attempts >= 0),
	CONSTRAINT `pairing_code_singleton` CHECK(id = 1)
);
--> statement-breakpoint
CREATE TABLE `device_token` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`name` TEXT NOT NULL,
	`platform` TEXT NOT NULL,
	`token_hash` TEXT NOT NULL UNIQUE,
	`paired_at` TEXT NOT NULL,
	`last_used_at` TEXT,
	CONSTRAINT `device_token_id_check` CHECK(length(id) BETWEEN 1 AND 64),
	CONSTRAINT `device_token_name_check` CHECK(length(name) BETWEEN 1 AND 80),
	CONSTRAINT `device_token_platform_check` CHECK(platform IN ('iphone', 'watch', 'windows', 'shortcuts')),
	CONSTRAINT `device_token_token_hash_check` CHECK(length(token_hash) = 64)
);
--> statement-breakpoint
CREATE TABLE `sync_change` (
	`seq` INTEGER PRIMARY KEY AUTOINCREMENT,
	`entity_type` TEXT NOT NULL,
	`entity_id` TEXT NOT NULL,
	`op` TEXT NOT NULL,
	`changed_at` TEXT NOT NULL,
	CONSTRAINT `sync_change_entity_type_check` CHECK(entity_type IN ('trainingPlan', 'workoutSession', 'trainingSet', 'personalGoal', 'foodLog', 'pantryItem', 'recipe', 'careerLead', 'bodyWeight', 'scheduleDone', 'healthDevice', 'appPreferences')),
	CONSTRAINT `sync_change_entity_id_check` CHECK(length(entity_id) BETWEEN 1 AND 200),
	CONSTRAINT `sync_change_op_check` CHECK(op IN ('upsert', 'delete'))
);
--> statement-breakpoint
CREATE TABLE `sync_feed` (
	`id` INTEGER PRIMARY KEY,
	`feed_id` TEXT NOT NULL,
	`dropped_through` INTEGER DEFAULT 0 NOT NULL,
	CONSTRAINT `sync_feed_feed_id_check` CHECK(length(feed_id) BETWEEN 1 AND 64),
	CONSTRAINT `sync_feed_dropped_through_check` CHECK(dropped_through >= 0),
	CONSTRAINT `sync_feed_singleton` CHECK(id = 1)
);
--> statement-breakpoint
CREATE INDEX `workout_session_finished` ON `workout_session`(`finished_at`, `started_at`);
--> statement-breakpoint
CREATE INDEX `training_set_exercise` ON `training_set`(`exercise_id`, `id`);
--> statement-breakpoint
CREATE INDEX `training_set_session` ON `training_set`(`workout_session_id`, `id`);
--> statement-breakpoint
CREATE INDEX `food_log_diary` ON `food_log`(`day`, `id`);
--> statement-breakpoint
CREATE INDEX `budget_outbox_state` ON `budget_outbox`(`state`, `seq`);
--> statement-breakpoint
CREATE INDEX `progress_media_list` ON `progress_media`(`kind`, `created_at`);
--> statement-breakpoint
CREATE INDEX `progress_media_content` ON `progress_media`(`sha256`);
--> statement-breakpoint
CREATE INDEX `pantry_item_list` ON `pantry_item`(`location`, `expires_on`);
--> statement-breakpoint
CREATE INDEX `pantry_item_gtin` ON `pantry_item`(`gtin`);
--> statement-breakpoint
CREATE INDEX `career_lead_due` ON `career_lead`(`next_due_on`);
--> statement-breakpoint
CREATE INDEX `career_log_lead` ON `career_log`(`lead_id`, `at`);
--> statement-breakpoint
CREATE INDEX `fdc_food_description` ON `fdc_food`(`description`);
--> statement-breakpoint
CREATE INDEX `fdc_food_key_food` ON `fdc_food_key`(`fdc_id`);
--> statement-breakpoint
CREATE INDEX `fdc_portion_food` ON `fdc_portion`(`fdc_id`);
--> statement-breakpoint
CREATE INDEX `ingredient_fdc_map_food` ON `ingredient_fdc_map`(`fdc_id`);
--> statement-breakpoint
CREATE INDEX `ingredient_fdc_rejection_food` ON `ingredient_fdc_rejection`(`fdc_id`);
--> statement-breakpoint
CREATE INDEX `price_observation_ingredient` ON `price_observation`(`canonical_ingredient_id`, `observed_on`);
--> statement-breakpoint
CREATE UNIQUE INDEX `dish_name_key_unique` ON `dish`(`name_key`, `disambiguator`);
--> statement-breakpoint
CREATE INDEX `dish_browse` ON `dish`(`deleted_at`, `primary_course`, `cuisine`);
--> statement-breakpoint
CREATE INDEX `dish_alias_dish` ON `dish_alias`(`dish_id`);
--> statement-breakpoint
CREATE UNIQUE INDEX `dish_merge_pair` ON `dish_merge_decision`(`dish_a_id`, `dish_b_id`);
--> statement-breakpoint
CREATE INDEX `dish_merge_status` ON `dish_merge_decision`(`status`, `created_at`);
--> statement-breakpoint
CREATE INDEX `recipe_list` ON `recipe`(`deleted_at`, `created_at`);
--> statement-breakpoint
CREATE INDEX `recipe_dish` ON `recipe`(`dish_id`, `deleted_at`);
--> statement-breakpoint
CREATE INDEX `recipe_browse` ON `recipe`(`deleted_at`, `course`, `cuisine`);
--> statement-breakpoint
CREATE UNIQUE INDEX `recipe_source_key` ON `recipe_source`(`source_id`, `source_key`);
--> statement-breakpoint
CREATE INDEX `recipe_source_recipe` ON `recipe_source`(`recipe_id`, `created_at`);
--> statement-breakpoint
CREATE INDEX `recipe_ingredient_canonical` ON `recipe_ingredient`(`canonical_ingredient_id`);
--> statement-breakpoint
CREATE UNIQUE INDEX `recipe_ingredient_position` ON `recipe_ingredient`(`recipe_id`, `position`);
--> statement-breakpoint
CREATE INDEX `recipe_ingredient_key` ON `recipe_ingredient`(`name_key`);
--> statement-breakpoint
CREATE UNIQUE INDEX `library_sync_item_url` ON `library_sync_item`(`source_id`, `canonical_url`);
--> statement-breakpoint
CREATE INDEX `library_sync_item_cursor` ON `library_sync_item`(`source_id`, `status`, `seq`);
--> statement-breakpoint
CREATE INDEX `body_weight_measured` ON `body_weight`(`deleted_at`, `measured_at`);
--> statement-breakpoint
CREATE INDEX `health_workout_started` ON `health_workout`(`deleted_at`, `started_at`);
--> statement-breakpoint
CREATE UNIQUE INDEX `sync_change_entity` ON `sync_change`(`entity_type`, `entity_id`);
--> statement-breakpoint
CREATE INDEX `sync_change_age` ON `sync_change`(`op`, `changed_at`);