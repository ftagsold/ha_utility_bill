-- costs are billed monthly, quarterly or yearly, an amount holds until a new one replaces it
create table rate (
  id serial primary key,
  -- the uid of a cost, empty for water and sewage
  cost_uid uuid,
  from_on date not null,
  -- months one amount covers
  every int not null check (every in (1, 3, 12)),
  amount numeric not null check (amount >= 0)
);
create unique index one_rate on rate (coalesce(cost_uid, '00000000-0000-0000-0000-000000000000'), from_on);

-- what was entered for the open period, as a yearly amount from its start
insert into rate (cost_uid, from_on, every, amount)
  select null, start_on, 12, water_invoice from period where not closed and water_invoice is not null;
insert into rate (cost_uid, from_on, every, amount)
  select c.uid, p.start_on, 12, c.amount from cost_item c join period p on p.id = c.period_id where not p.closed and c.amount is not null;

alter table period drop column water_invoice;
alter table cost_item drop column amount;

-- electricity meters without Home Assistant, read by hand
create table energy_reading (
  id serial primary key,
  period_id int not null references period,
  source text not null check (source in ('heating', 'hot_water', 'household', 'landlord')),
  kind text not null check (kind in ('start', 'interim', 'end')),
  -- only for readings in between, start and end are the edges of the period
  day date,
  value numeric not null check (value >= 0),
  -- taken over from the previous bill, cannot be changed
  carried boolean not null default false,
  entered_by text not null,
  entered_at timestamptz not null default now(),
  check ((kind = 'interim') = (day is not null))
);
create unique index one_energy_edge on energy_reading (period_id, source, kind) where kind in ('start', 'end');
create unique index one_energy_day on energy_reading (period_id, source, day) where kind = 'interim';

-- price per kWh of the meters read by hand, valid until the next entry
create table energy_price (
  from_on date primary key,
  price numeric not null check (price >= 0)
);
