-- a main water meter measures the whole house; its total is split against the sub-meters
alter table meter add column main boolean not null default false;
