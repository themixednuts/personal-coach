-- What a place's dumbbells weigh moves into the sizes of all its gear. A range was dumbbells of
-- every weight in it. How many there are of each was never asked, so it stays unknown.
--
-- A plan that had weights gets a new version, first in the change feed, so an app that kept the
-- old one fetches it again instead of saving over it.
DELETE FROM `sync_change` WHERE `entity_type` = 'trainingPlan' AND EXISTS (
	SELECT 1 FROM `training_plan`, json_each(`training_plan`.`payload`, '$.locations') AS place
	WHERE json_type(place.value, '$.dumbbellIncrements') = 'object'
);
--> statement-breakpoint
INSERT INTO `sync_change`(`entity_type`, `entity_id`, `op`, `changed_at`)
SELECT 'trainingPlan', `id`, 'upsert', strftime('%Y-%m-%dT%H:%M:%fZ', 'now') FROM `training_plan` WHERE EXISTS (
	SELECT 1 FROM json_each(`payload`, '$.locations') AS place
	WHERE json_type(place.value, '$.dumbbellIncrements') = 'object'
);
--> statement-breakpoint
UPDATE `training_plan` SET `version` = `version` + 1 WHERE EXISTS (
	SELECT 1 FROM json_each(`payload`, '$.locations') AS place
	WHERE json_type(place.value, '$.dumbbellIncrements') = 'object'
);
--> statement-breakpoint
UPDATE `training_plan` SET `payload` = json_set(`payload`, '$.locations', (
	SELECT json_group_array(json(converted)) FROM (
		SELECT json_remove(json_set(place.value, '$.sizes', json(CASE
			WHEN json_type(place.value, '$.dumbbellIncrements.weightsLb') = 'array' THEN json_object('dumbbells', (
				SELECT json_group_array(json_object('weight', weight.value, 'unit', 'lb', 'count', NULL))
				FROM json_each(place.value, '$.dumbbellIncrements.weightsLb') AS weight
			))
			WHEN json_type(place.value, '$.dumbbellIncrements') = 'object' THEN json_object('dumbbellRange', json_object(
				'min', json_extract(place.value, '$.dumbbellIncrements.minLb'),
				'max', json_extract(place.value, '$.dumbbellIncrements.maxLb'),
				'step', json_extract(place.value, '$.dumbbellIncrements.stepLb'),
				'unit', 'lb', 'adjustable', json('false'), 'count', NULL
			))
			ELSE '{}'
		END)), '$.dumbbellIncrements') AS converted
		FROM json_each(`payload`, '$.locations') AS place ORDER BY place.key
	)
)) WHERE json_type(`payload`, '$.locations') = 'array';