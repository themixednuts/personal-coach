CREATE TABLE `mirror_record` (
	`entity_type` TEXT NOT NULL,
	`entity_id` TEXT NOT NULL,
	`payload` TEXT NOT NULL,
	`changed_at` TEXT NOT NULL,
	`generation` INTEGER NOT NULL,
	CONSTRAINT `mirror_record_pk` PRIMARY KEY(`entity_type`, `entity_id`),
	CONSTRAINT `mirror_record_entity_type_check` CHECK(length(entity_type) BETWEEN 1 AND 64),
	CONSTRAINT `mirror_record_entity_id_check` CHECK(length(entity_id) BETWEEN 1 AND 200),
	CONSTRAINT `mirror_record_payload_check` CHECK(json_valid(payload))
) WITHOUT ROWID;
--> statement-breakpoint
CREATE TABLE `pending_mutation` (
	`seq` INTEGER PRIMARY KEY AUTOINCREMENT,
	`request_id` TEXT NOT NULL UNIQUE,
	`method` TEXT NOT NULL,
	`path` TEXT NOT NULL,
	`body` TEXT NOT NULL,
	`base_version` INTEGER,
	`state` TEXT DEFAULT 'queued' NOT NULL,
	`attempts` INTEGER DEFAULT 0 NOT NULL,
	`message` TEXT,
	`created_at` TEXT NOT NULL,
	CONSTRAINT `pending_mutation_request_id_check` CHECK(length(request_id) BETWEEN 8 AND 64),
	CONSTRAINT `pending_mutation_method_check` CHECK(method IN ('POST', 'PUT', 'PATCH', 'DELETE')),
	CONSTRAINT `pending_mutation_path_check` CHECK(length(path) BETWEEN 4 AND 600),
	CONSTRAINT `pending_mutation_body_check` CHECK(json_valid(body)),
	CONSTRAINT `pending_mutation_state_check` CHECK(state IN ('queued', 'sent', 'conflict', 'rejected')),
	CONSTRAINT `pending_mutation_attempts_check` CHECK(attempts >= 0)
);
--> statement-breakpoint
CREATE TABLE `sync_state` (
	`id` INTEGER PRIMARY KEY,
	`since` TEXT,
	`generation` INTEGER DEFAULT 0 NOT NULL,
	`synced_at` TEXT,
	CONSTRAINT `sync_state_singleton` CHECK(id = 1)
);