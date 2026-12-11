-- heating circulator and hot water circulation pump, hand-read like the other electricity meters
alter table energy_reading drop constraint energy_reading_source_check;
alter table energy_reading add constraint energy_reading_source_check
  check (source in ('heating', 'hot_water', 'household', 'landlord', 'pump', 'heating_pump', 'circulation_pump'));
