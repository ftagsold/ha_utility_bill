-- optional upstream total meter of the heat pump, read like the other hand-read sources
alter table energy_reading drop constraint energy_reading_source_check;
alter table energy_reading add constraint energy_reading_source_check
  check (source in ('heating', 'hot_water', 'household', 'landlord', 'pump'));
