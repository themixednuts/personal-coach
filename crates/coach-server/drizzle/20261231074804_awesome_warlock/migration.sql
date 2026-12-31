CREATE TABLE `push_device` (
	`id` TEXT PRIMARY KEY NOT NULL,
	`name` TEXT NOT NULL,
	`endpoint` TEXT NOT NULL,
	`public_key` BLOB NOT NULL,
	`auth` BLOB NOT NULL,
	`origin` TEXT NOT NULL,
	`added_at` TEXT NOT NULL,
	`last_sent_at` TEXT,
	CONSTRAINT `push_device_id_check` CHECK(length(id) = 64),
	CONSTRAINT `push_device_name_check` CHECK(length(name) BETWEEN 1 AND 80),
	CONSTRAINT `push_device_public_key_check` CHECK(length(public_key) = 65),
	CONSTRAINT `push_device_auth_check` CHECK(length(auth) = 16)
);
--> statement-breakpoint
CREATE TABLE `workout_told` (
	`kind` TEXT PRIMARY KEY NOT NULL,
	`since` TEXT NOT NULL,
	CONSTRAINT `workout_told_kind_check` CHECK(kind IN ('rest', 'pause'))
) WITHOUT ROWID;