-- optional landlord overview PDF kept alongside a bill
alter table bill add column landlord_file_id uuid references file;
