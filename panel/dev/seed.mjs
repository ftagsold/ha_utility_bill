// Development only: fills an empty local setup with ten billed years and a running one.
// panel/dev/pod.sh reset && panel/dev/pod.sh up && node panel/dev/seed.mjs [folder with cold.jpg and warm.jpg]
// Needs the real date: the years before the current one are billed, the current one stays open.
import { readFileSync, existsSync } from "node:fs";

const base = process.env.BASE ?? "http://127.0.0.1:8199";
const folder = process.argv[2];
// smallest thing that passes as a JPEG
const tiny = Buffer.from("/9j/4AAQSkZJRgABAQEASABIAAD/2wBDAP//////////////////////////////////////////////////////////////////////////////////////wgALCAABAAEBAREA/8QAFBABAAAAAAAAAAAAAAAAAAAAAP/aAAgBAQABPxA=", "base64");
const photo = (water) => (folder && existsSync(`${folder}/${water}.jpg`) ? readFileSync(`${folder}/${water}.jpg`) : tiny);

const today = new Date().toISOString().slice(0, 10);
const current = Number(today.slice(0, 4));
const first = current - 10;

// the same numbers on every run
let seed = 7;
const random = () => ((seed = (seed * 16807) % 2147483647) - 1) / 2147483646;
const vary = (value, spread) => value * (1 + (random() * 2 - 1) * spread);
const round = (value, digits) => Number(value.toFixed(digits));
const money = (value) => value.toFixed(2);

async function call(role, method, path, body) {
  const init = { method };
  if (body instanceof FormData) init.body = body;
  else if (body !== undefined) Object.assign(init, { body: JSON.stringify(body), headers: { "content-type": "application/json" } });
  const response = await fetch(`${base}/${role}${path}`, init);
  const text = await response.text();
  if (!response.ok) throw new Error(`${method} ${path}: ${response.status} ${text}`);
  return text ? JSON.parse(text) : {};
}
const landlord = (method, path, body) => call("landlord", method, path, body);
const state = () => landlord("GET", "/state");

async function read(meter, kind, value) {
  const form = new FormData();
  form.append("meter", String(meter.id));
  form.append("kind", kind);
  form.append("value", String(value));
  form.append("photo", new Blob([photo(meter.water)], { type: "image/jpeg" }), "zaehler.jpg");
  await call(meter.party === "tenant" ? "tenant" : "landlord", "POST", "/readings", form);
}

const day = (y, m, d = 1) => `${y}-${String(m).padStart(2, "0")}-${String(d).padStart(2, "0")}`;

// ---- start ----

if ((await state()).period) throw new Error("Schon eingerichtet. Zuerst: panel/dev/pod.sh reset && panel/dev/pod.sh up");
await landlord("POST", "/setup", {
  tenancy: { name: "Familie Berger", lines: ["Lindenweg 12, OG", "79100 Freiburg"], salutation: "Liebe Familie Berger," },
  start_on: day(first, 1), down_payment: "190",
});
await landlord("PUT", "/settings", { landlord: { name: "Erika Muster", lines: ["Lindenweg 12", "79100 Freiburg"], iban: "DE02 1203 0000 0000 2020 51" } });
await landlord("PUT", "/entities", { manual: ["heating", "hot_water"] });

for (const [name, party] of [["Bad", "tenant"], ["Küche", "tenant"], ["Bad", "landlord"], ["Küche", "landlord"], ["Garten", "landlord"]]) {
  await landlord("POST", "/rooms", { name, party, cold: 1, warm: name === "Garten" ? 0 : 1 });
}
const costs = [
  { name: "Grundsteuer", key: "Wohnfläche m²", tenant_units: "85", total_units: "210", yearly: 410, every: 12 },
  { name: "Gebäudeversicherung", key: "Wohnfläche m²", tenant_units: "85", total_units: "210", yearly: 620, every: 12 },
  { name: "Müllabfuhr", key: "Personen", tenant_units: "3", total_units: "5", yearly: 290, every: 3 },
  { name: "Schornsteinfeger", key: "Prozent", tenant_units: "50", total_units: "100", yearly: 95, every: 12 },
];
for (const c of costs) await landlord("POST", "/costs", { name: c.name, key: c.key, tenant_units: c.tenant_units, total_units: c.total_units });

// ---- what the house uses ----

// cubic metres a year, per meter
const water = { "tenant Bad cold": 28, "tenant Bad warm": 17, "tenant Küche cold": 14, "tenant Küche warm": 6, "landlord Bad cold": 22, "landlord Bad warm": 13, "landlord Küche cold": 11, "landlord Küche warm": 5, "landlord Garten cold": 18 };
const values = {};
// share of a year's heating per month, January first
const season = [0.17, 0.15, 0.13, 0.08, 0.04, 0.013, 0.013, 0.014, 0.03, 0.08, 0.12, 0.16];
const energy = { heating: 9800, hot_water: 4100, household: 31200, heating_pump: 1200, circulation_pump: 640, pump: 52000 };
const prices = { [first]: [[1, 0.27]], [first + 3]: [[4, 0.29]], [first + 6]: [[9, 0.38]], [first + 7]: [[3, 0.42]], [first + 8]: [[7, 0.35]], [first + 10]: [[1, 0.33]] };
let downPayment = 190;

async function year(y, open) {
  let s = await state();
  // a main water meter in the cellar and a total meter for the heat pump from the eighth year on,
  // both count more than their sub-meters, so the bills show a difference the tenants share
  const totals = y >= first + 7;
  if (y === first + 7) {
    await landlord("POST", "/main-meters", { name: "Keller", party: "landlord", entity: "", split: { tenant_units: "3", total_units: "5" }, digits: 5, decimals: 3 });
    await landlord("PUT", "/splits", { pump_split: { tenant_units: "1", total_units: "2" } });
    s = await state();
  }
  const meters = s.meters.filter((m) => !m.main);
  const main = s.meters.find((m) => m.main);
  const key = (m) => `${m.party} ${m.room} ${m.water}`;

  if (y > first) await landlord("PUT", "/down-payments", { month: day(y, 1), amount: String(downPayment) });
  // smart meter for the tenants' household electricity from the fifth year on
  if (y === first + 4) await landlord("PUT", "/entities", { manual: ["heating", "hot_water", "household"] });
  // both pumps got their own meters in the seventh year
  const pumps = ["heating_pump", "circulation_pump"];
  if (y === first + 6) await landlord("PUT", "/entities", { manual: ["heating", "hot_water", "household", ...pumps] });
  if (y === first + 7) await landlord("PUT", "/entities", { manual: ["heating", "hot_water", "household", ...pumps, "pump"] });
  const manual = totals ? ["heating", "hot_water", "household", ...pumps, "pump"]
    : y >= first + 6 ? ["heating", "hot_water", "household", ...pumps] : y >= first + 4 ? ["heating", "hot_water", "household"] : ["heating", "hot_water"];
  for (const source of manual) {
    if (!s.energy_readings.some((r) => r.source === source && r.kind === "start")) {
      await landlord("POST", "/energy-readings", { source, kind: "start", value: money(energy[source]) });
    }
  }
  for (const [month, price] of prices[y] ?? []) await landlord("PUT", "/prices", { from_on: day(y, month), price: String(price) });

  for (const m of meters) {
    if (!m.readings.some((r) => r.kind === "start")) {
      values[m.id] = round(vary(40, 0.5), 3);
      await read(m, "start", values[m.id]);
    }
  }
  if (main && !main.readings.some((r) => r.kind === "start")) {
    values[main.id] = 1840.25;
    await read(main, "start", values[main.id]);
  }

  // the total meter counts heating, hot water and both pumps, plus standby nobody else measures
  const at = { heating: energy.heating, hot_water: energy.hot_water, pump: energy.pump };
  const pumpsYear = vary(260, 0.1) + vary(140, 0.1);
  const standby = vary(420, 0.15);
  const total = (share) => at.pump + (energy.heating - at.heating) + (energy.hot_water - at.hot_water) + (pumpsYear + standby) * share;

  // heating month by month, warm water every quarter, household once a year
  const cold = vary(1, 0.15);
  const heating = 5200 * cold;
  const until = open ? Number(today.slice(5, 7)) : 12;
  for (let month = 2; month <= until; month++) {
    energy.heating += heating * season[month - 2];
    await landlord("POST", "/energy-readings", { source: "heating", kind: "interim", day: day(y, month), value: money(energy.heating) });
    if (month % 3 === 1) {
      energy.hot_water += vary(380, 0.1);
      await landlord("POST", "/energy-readings", { source: "hot_water", kind: "interim", day: day(y, month), value: money(energy.hot_water) });
    }
    if (totals) await landlord("POST", "/energy-readings", { source: "pump", kind: "interim", day: day(y, month), value: money(total((month - 1) / 12)) });
  }
  if (y === first + 4) {
    await landlord("POST", "/corrections", { target: "heating", kwh: "140", cost: "47.60", note: "Zähler im Februar drei Tage ausgefallen" });
  }
  // the warm water meter in the tenants' bath was replaced
  if (y === first + 5) {
    const m = meters.find((x) => key(x) === "tenant Bad warm");
    values[m.id] = round(values[m.id] + 8.4, 3);
    await landlord("POST", `/meters/${m.id}/swap`, { old_end: String(values[m.id]), new_start: "0", digits: 5, decimals: 3 });
    values[m.id] = 0;
  }

  // ---- amounts, each holds until the next one ----

  const used = meters.reduce((sum, m) => sum + water[key(m)], 0);
  const perCubic = 4.1 + (y - first) * 0.12;
  const growth = 1.025 ** (y - first);
  const rate = (cost_id, from_on, every, yearly) => landlord("POST", "/rates", { cost_id, from_on, every, amount: money((yearly * every) / 12) });
  // the water works bill yearly, then quarterly, then monthly with a raise in the middle of the year
  const era = y - first < 4 ? 12 : y - first < 7 ? 3 : 1;
  if (y === first || y - first === 4 || y - first >= 7) await rate(null, day(y, 1), era, vary(used * perCubic, 0.04) * (era === 1 ? 0.96 : 1));
  if (era === 1) await rate(null, day(y, 7), 1, vary(used * perCubic, 0.04) * 1.04);
  for (const c of costs) {
    const item = s.costs.find((x) => x.name === c.name);
    // new property tax from the ninth year on, insurance and waste go up every year, the rest every third
    const changes = c.name === "Grundsteuer" ? y === first || y - first === 9 : c.name === "Schornsteinfeger" ? (y - first) % 3 === 0 : true;
    if (changes) await rate(item.id, day(y, 1), c.every, c.yearly * growth * (c.name === "Grundsteuer" && y - first >= 9 ? 1.35 : 1));
  }
  if (open) return;

  // ---- end of the year ----

  let subs = 0;
  for (const m of meters) {
    const used = vary(water[key(m)], 0.2);
    subs += used;
    values[m.id] = round(values[m.id] + used, 3);
    await read(m, "end", values[m.id]);
  }
  // a dripping tap in the cellar and the hose bib: the main meter counts a bit more
  if (main) {
    values[main.id] = round(values[main.id] + subs + vary(9, 0.3), 3);
    await read(main, "end", values[main.id]);
  }
  energy.heating += heating * season[11];
  energy.hot_water += vary(380, 0.1);
  energy.household += vary(2900, 0.12);
  energy.heating_pump += pumpsYear * 0.65;
  energy.circulation_pump += pumpsYear * 0.35;
  if (totals) energy.pump = total(1);
  for (const source of manual) await landlord("POST", "/energy-readings", { source, kind: "end", value: money(energy[source]) });
  // the tenants missed two payments
  if (y === first + 2) await landlord("PUT", "/period", { end_on: day(y, 12, 31), paid_override: String(downPayment * 10) });

  const after = await state();
  if (after.missing.length) throw new Error(`${y}: ${after.missing.join(", ")}`);
  const suggestion = Number(after.preview.suggestion);
  await landlord("POST", "/bill", { period: after.period.id, down_payment: String(suggestion), from: day(current + 1, 1), landlord_copy: true });
  downPayment = suggestion;
  console.log(`${y}: ${after.preview.figures.total} € Kosten, ${after.preview.figures.balance} € Saldo, neue Vorauszahlung ${suggestion} €`);
}

for (let y = first; y < current; y++) await year(y, false);
await year(current, true);
console.log(`${current}: läuft, Stand ${today}`);
