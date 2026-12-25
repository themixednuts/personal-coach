CREATE TABLE `usual_sleep` (
	`id` INTEGER PRIMARY KEY,
	`asleep` TEXT,
	`awake` TEXT,
	`said_at` TEXT NOT NULL,
	CONSTRAINT `usual_sleep_asleep_check` CHECK(asleep GLOB '[0-2][0-9]:[0-5][0-9]'),
	CONSTRAINT `usual_sleep_awake_check` CHECK(awake GLOB '[0-2][0-9]:[0-5][0-9]'),
	CONSTRAINT `usual_sleep_singleton` CHECK(id = 1),
	CONSTRAINT `usual_sleep_both` CHECK((asleep IS NULL) = (awake IS NULL))
);