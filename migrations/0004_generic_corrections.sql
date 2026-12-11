-- corrections used to be electricity only; now they adjust any bill line
-- (heating, hot_water, household, water, or fixed:<uuid>)
alter table correction drop constraint correction_source_check;
alter table correction rename column source to target;
