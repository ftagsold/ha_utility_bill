-- disappears after the next bill, together with its meters
alter table room add column retired boolean not null default false;
