create table settings (
  id boolean primary key default true check (id),
  data jsonb not null
);

create table tenancy (
  id serial primary key,
  name text not null,
  lines text[] not null,
  salutation text not null,
  current boolean not null default true
);
create unique index one_current_tenancy on tenancy (current) where current;

create table period (
  id serial primary key,
  start_on date not null,
  end_on date not null check (end_on > start_on),
  water_invoice numeric check (water_invoice >= 0),
  paid_override numeric check (paid_override >= 0),
  closed boolean not null default false
);
create unique index one_open_period on period (closed) where not closed;

create table room (
  id serial primary key,
  name text not null,
  party text not null check (party in ('landlord', 'tenant')),
  position int not null default 0,
  -- still part of old bills
  hidden boolean not null default false
);

create table meter (
  id serial primary key,
  room_id int not null references room on delete cascade,
  water text not null check (water in ('cold', 'warm')),
  -- tells several meters of a room apart, may be empty
  name text not null default '',
  digits int not null check (digits between 1 and 9),
  decimals int not null check (decimals between 0 and 4),
  -- billed one last time, then gone
  retired boolean not null default false,
  hidden boolean not null default false
);

create table file (
  id uuid primary key,
  path text not null unique,
  sha256 text not null,
  mime text not null,
  party text not null check (party in ('landlord', 'tenant')),
  tenancy_id int references tenancy,
  created_at timestamptz not null default now()
);

create table reading (
  id serial primary key,
  meter_id int not null references meter on delete cascade,
  period_id int not null references period,
  kind text not null check (kind in ('start', 'swap_out', 'swap_in', 'end')),
  value numeric not null check (value >= 0),
  file_id uuid references file,
  ocr text,
  -- taken over from the previous bill, cannot be changed
  carried boolean not null default false,
  entered_by text not null,
  entered_at timestamptz not null default now(),
  -- corrected later, kept for the record
  replaced boolean not null default false
);
create unique index one_reading on reading (meter_id, period_id, kind) where not replaced and kind in ('start', 'end');

create table energy_state (
  source text not null,
  entity text not null,
  raw numeric not null,
  -- last time Home Assistant reported it
  seen timestamptz not null,
  primary key (source, entity)
);

-- implausible meter values, wait for the landlord
create table energy_hold (
  id serial primary key,
  source text not null,
  entity text not null,
  raw numeric not null,
  price numeric not null,
  since timestamptz not null,
  unique (source, entity)
);

create table energy_day (
  source text not null,
  day date not null,
  kwh numeric not null,
  cost numeric not null,
  primary key (source, day)
);

create table correction (
  id serial primary key,
  period_id int not null references period,
  source text not null check (source in ('heating', 'hot_water', 'household')),
  kwh numeric not null,
  cost numeric not null,
  note text not null
);

create table cost_item (
  id serial primary key,
  -- same in every period, so bills can be compared
  uid uuid not null,
  period_id int not null references period,
  name text not null,
  amount numeric check (amount >= 0),
  key text not null,
  tenant_units numeric not null check (tenant_units >= 0),
  total_units numeric not null check (total_units >= tenant_units and total_units > 0),
  unique (period_id, uid)
);

create table down_payment (
  tenancy_id int not null references tenancy,
  month date not null check (extract(day from month) = 1),
  amount numeric not null check (amount >= 0),
  primary key (tenancy_id, month)
);

create table bill (
  id serial primary key,
  period_id int not null unique references period,
  tenancy_id int not null references tenancy,
  figures jsonb not null,
  monthly jsonb not null,
  down_payment jsonb not null,
  file_id uuid not null references file,
  created_by text not null,
  created_at timestamptz not null default now()
);
