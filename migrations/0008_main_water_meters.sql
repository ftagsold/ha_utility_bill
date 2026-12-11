-- main water meters move out of rooms into their own configuration:
-- no room, their own party, an optional HA entity, their own difference split,
-- and sub-meters point at the main meter they belong to.
alter table meter alter column room_id drop not null;
alter table meter add column party text check (party in ('tenant', 'landlord'));
alter table meter add column entity text;
alter table meter add column main_split jsonb;
alter table meter add column main_id int references meter;
