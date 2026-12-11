// Types of the service, number formats and access through Home Assistant.

export interface Hass {
  fetchWithAuth(path: string, init?: RequestInit): Promise<Response>;
  callWS<T>(message: Record<string, unknown>): Promise<T>;
  states: Record<string, { entity_id: string; state: string; attributes: Record<string, any> }>;
  themes?: { darkMode?: boolean; themes?: Record<string, any> };
}

export interface Reading {
  kind: "start" | "swap_out" | "swap_in" | "end";
  value: string;
  file_id: string | null;
  carried: boolean;
  entered_by: string;
  entered_at: string;
}
export interface Meter {
  id: number;
  room_id: number;
  room: string;
  party: Party;
  water: "cold" | "warm";
  name: string;
  /** "Kaltwasser", with a number or name if the room has several. */
  label: string;
  digits: number;
  decimals: number;
  retired: boolean;
  main?: boolean;
  main_id?: number | null;
  entity?: string | null;
  main_split?: Split;
  readings: Reading[];
}
export type Party = "landlord" | "tenant";
export interface Change {
  id: string;
  name: string;
  unit: string;
  previous: string | null;
  current: string | null;
  status: "compared" | "new" | "dropped";
  difference: string | null;
  percent: string | null;
}
export interface Line { id: string; name: string; share: string; total: string }
export interface Figures {
  lines: Line[];
  total: string;
  paid: string;
  balance: string;
  input: { start: string; end: string };
  /** Missing in old bills. */
  differences?: Difference[];
}
export interface Difference { id: string; name: string; unit: string; total: string; measured: string; difference: string; tenant: string; tenant_cost: string; scaled: boolean }
export interface Bill {
  id: number;
  label: string;
  figures: Figures;
  comparison: { costs: Change[]; usage: Change[]; total: Change; per_day: boolean } | null;
  down_payment: { old: string; new: string; from: string };
  landlord_file?: boolean;
}
/** Amount per month, quarter or year, valid until a later one. */
export interface Rate { id: number; cost_uid: string | null; from_on: string; every: 1 | 3 | 12; amount: string }
/** Amounts of one cost, their sum in the period, and days at its start without any. */
/** A fixed cost as it is now, with the tenants' part of an average month. */
export interface Fixed { name: string; key?: string; tenant_units?: string; total_units?: string; rate: { from: string; every: 1 | 3 | 12; amount: string }; monthly: string; water?: boolean; share?: string; estimated?: boolean }
export const intervals: [string, string][] = [["1", "monatlich"], ["3", "vierteljährlich"], ["12", "jährlich"]];
export const interval = (every: number) => intervals.find(([v]) => v === String(every))?.[1] ?? "";
export interface Billed { rates: Rate[]; amount: string | null; gaps: [string, string][] }
export interface Cost extends Billed { id: number; uid: string; name: string; key: string; tenant_units: string; total_units: string; deletable?: boolean }
export interface EnergyReading { id: number; source: Source; kind: "start" | "interim" | "end"; day: string | null; value: string; carried: boolean; entered_by: string; entered_at: string }
export interface Room { id: number; name: string; party: Party; position: number; retired: boolean }
export interface Address { name: string; lines: string[]; salutation: string }
export interface Split { tenant_units: string; total_units: string }
export interface Settings {
  landlord: { name: string; lines: string[]; iban: string };
  entities: Entities;
  pump_split: Split;
}
export type Source = "heating" | "hot_water" | "household" | "landlord" | "pump" | "heating_pump" | "circulation_pump";
export type Entities = { price: string; price_off: boolean; manual: Source[] } & Record<Source, string[]>;
export type HassEntity = Hass["states"][string];
interface Usage { kwh: string; cost: string }
export interface State {
  role: Party;
  today: string;
  tenancy: Address | null;
  bills: Bill[];
  period: {
    id: number; start_on: string; end_on: string; label: string; opens_on: string; open: boolean; ended: boolean;
    paid_override?: string | null;
  } | null;
  down_payment: { current: string; next: { from: string; amount: string } | null; all: { from: string; amount: string }[] | null };
  energy: {
    heating: Usage; hot_water: Usage & { share: string | null }; household: Usage | null; landlord?: { kwh: string };
    heating_pump?: Usage | null; circulation_pump?: Usage | null;
    monthly: Record<string, string>; cost_so_far: string; paid_so_far: string;
  };
  meters: Meter[];
  fixed: Fixed[];
  // landlord only
  settings: Settings;
  seen: { source: Source; entity: string; seen: string }[];
  rooms: Room[];
  costs: Cost[];
  water: Billed;
  energy_readings: EnergyReading[];
  prices: { from: string; price: string }[];
  corrections: { id: number; target: string; kwh: string; cost: string; note: string }[];
  holds: { id: number; source: string; entity: string; raw: string; last: string; since: string }[];
  missing: string[];
  warnings: string[];
  estimate: { total: string; monthly: string; verdict: "too_low" | "fits" | "too_high" } | null;
  preview: { suggestion?: string; figures?: Figures; error?: string } | null;
}

// ---- service ----

export class Api {
  constructor(public hass: Hass) {}

  async send(method: string, path: string, body?: unknown): Promise<Response> {
    const form = body instanceof FormData;
    let response: Response;
    try {
      response = await this.hass.fetchWithAuth(`/api/utility_billing${path}`, {
        method,
        headers: body === undefined || form ? {} : { "Content-Type": "application/json" },
        body: body === undefined ? undefined : form ? body : JSON.stringify(body),
      });
    } catch {
      throw new Error("Keine Verbindung. Bitte später erneut versuchen.");
    }
    if (!response.ok) {
      const text = await response.json().then((e) => e.error, () => null);
      throw new Error(typeof text === "string" ? text : "Das hat nicht geklappt. Bitte später erneut versuchen.");
    }
    return response;
  }

  async json<T>(method: string, path: string, body?: unknown): Promise<T> {
    return (await this.send(method, path, body)).json();
  }

  /** The app and new tabs send no login, so the address itself is signed for a moment. */
  async open(path: string): Promise<void> {
    const signed = await this.hass.callWS<{ path: string }>({
      type: "auth/sign_path", path: `/api/utility_billing${path}`, expires: 60,
    });
    const link = document.createElement("a");
    link.href = signed.path;
    link.target = "_blank";
    link.rel = "noopener";
    document.body.append(link);
    link.click();
    link.remove();
  }
}

// ---- formats ----

export const number = (value: string | number, digits = 0): string =>
  Number(value).toLocaleString("de-DE", { minimumFractionDigits: digits, maximumFractionDigits: digits });
export const euro = (value: string | number): string => `${number(value, 2)} €`;
export const kwh = (value: string | number): string => `${number(value)} kWh`;
/** As many decimals as needed, for input fields. */
export const plain = (value: string | number | null | undefined): string =>
  value === null || value === undefined || value === "" ? "" : Number(value).toLocaleString("de-DE", { maximumFractionDigits: 4, useGrouping: false });

/** Amount for an input field. */
export const amount = (value: string | null | undefined): string =>
  value === null || value === undefined ? "" : number(value, 2).replace(/\./g, "");

const local = (day: string) => new Date(`${day}T12:00:00`);
export const date = (day: string): string => local(day).toLocaleDateString("de-DE", { day: "numeric", month: "long", year: "numeric" });
export const dayMonth = (day: string): string => local(day).toLocaleDateString("de-DE", { day: "numeric", month: "long" });
export const month = (day: string): string => local(day).toLocaleDateString("de-DE", { month: "long", year: "numeric" });
export const monthLetter = (day: string): string => local(day).toLocaleDateString("de-DE", { month: "narrow" });

/** 01.03.2027, for lists of dates. */
export const short = (day: string): string => local(day).toLocaleDateString("de-DE", { day: "2-digit", month: "2-digit", year: "numeric" });

/** First of the month, some months later. */
export function firstOfMonth(day: string, later: number): string {
  const [y, m] = day.split("-").map(Number);
  const total = y * 12 + m - 1 + later;
  return `${Math.floor(total / 12)}-${String((total % 12) + 1).padStart(2, "0")}-01`;
}

/** Down payments change with a month, so any chosen day becomes its first. */
export function snapToMonth(event: Event): void {
  const input = event.target as HTMLInputElement;
  if (input.value) input.value = `${input.value.slice(0, 8)}01`;
}

/** German input to the decimal text of the service. A lone dot is a decimal point only on meters. */
export function parse(text: string, meter = false): string | null {
  let t = text.replace(/[\s€]/g, "");
  if (t.includes(",")) t = t.replace(/\./g, "").replace(",", ".");
  else if (!meter && /^\d{1,3}(\.\d{3})+$/.test(t)) t = t.replace(/\./g, "");
  return /^-?\d+(\.\d+)?$/.test(t) ? t : null;
}

// ---- meters ----

export const startOf = (m: Meter) => m.readings.find((r) => r.kind === "start");
export const endOf = (m: Meter) => m.readings.find((r) => r.kind === "end");
/** What the next reading of the same device is compared with. */
export const baseOf = (m: Meter) => m.readings.findLast((r) => r.kind === "swap_in") ?? startOf(m);

/** Consumption of the period, all devices of a replaced meter together. */
export function usage(m: Meter, end: number): number {
  let start = Number(startOf(m)?.value ?? 0);
  let sum = 0;
  for (const r of m.readings) {
    if (r.kind === "swap_out") sum += Number(r.value) - start;
    if (r.kind === "swap_in") start = Number(r.value);
  }
  return sum + end - start;
}

/** Which reading is needed now. */
export function todo(m: Meter, open: boolean): "start" | "end" | null {
  if (!startOf(m)) return "start";
  return open && !endOf(m) ? "end" : null;
}

// ---- entities ----

const numeric = (e: HassEntity) => e.state !== "" && Number.isFinite(Number(e.state));

/** Meters that count electricity. */
export const isMeter = (e: HassEntity): boolean =>
  ["Wh", "kWh", "MWh"].includes(e.attributes.unit_of_measurement) && e.attributes.state_class !== "measurement";
/** Anything with a number may be a price, the likely ones are listed first. */
export const isPrice = (e: HassEntity): boolean =>
  /^(sensor|number|input_number)\./.test(e.entity_id) && (likelyPrice(e) || (numeric(e) && !e.attributes.device_class));
export const likelyPrice = (e: HassEntity): boolean => /\/\s*(k|M)?Wh$/.test(e.attributes.unit_of_measurement ?? "");
export const entityName = (e: HassEntity | undefined, id: string): string => e?.attributes.friendly_name ?? id;
export const entityValue = (e: HassEntity | undefined): string =>
  !e ? "Nicht gefunden" : numeric(e) ? `${Number(e.state).toLocaleString("de-DE", { maximumFractionDigits: 4 })} ${e.attributes.unit_of_measurement ?? ""}`.trim() : "Gerade kein Wert";
