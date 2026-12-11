// Tabs of the landlord.

import { html, nothing, type TemplateResult } from "lit";
import { amount, date, euro, firstOfMonth, kwh, interval, intervals, month, number, parse, plain, short, snapToMonth, todo, entityName, entityValue, isMeter, isPrice, likelyPrice, type Billed, type Cost, type Entities, type HassEntity, type Source, type Split, type Meter, type Room } from "./lib";
import type { Field, Panel } from "./panel";
import { balance, differences, heatingChart, icon, row, verdict, verdictTag } from "./ui";

const lines = (text: string) => text.split("\n").map((l) => l.trim()).filter(Boolean);
const sources: Record<string, string> = { heating: "Heizung", hot_water: "Warmwasser", household: "Haushaltsstrom", landlord: "Eigener Strom", pump: "Wärmepumpe gesamt", heating_pump: "Umwälzpumpe", circulation_pump: "Zirkulationspumpe" };

/** Correction dialog fields; kWh only shows for electricity targets, rebuilt when the target changes. */
function correctionFields(v: Record<string, string>, costs: Cost[]): Field[] {
  const target = v.target ?? "heating";
  const options: [string, string][] = [["heating", "Heizung"], ["hot_water", "Warmwasser"], ["household", "Haushaltsstrom"], ["water", "Wasser und Abwasser"], ...costs.map((c) => [`fixed:${c.uid}`, c.name] as [string, string])];
  const fields: Field[] = [{ name: "target", label: "Für", type: "select", value: target, options }];
  if (["heating", "hot_water", "household"].includes(target)) fields.push({ name: "kwh", label: "kWh", type: "number", value: v.kwh });
  fields.push({ name: "cost", label: "Betrag", type: "number", value: v.cost }, { name: "note", label: "Grund", value: v.note });
  return fields;
}

/** Human label for a correction target: electricity source, water, or a fixed cost by its name. */
function correctionName(costs: Cost[], target: string): string {
  return sources[target] ?? (target === "water" ? "Wasser und Abwasser" : costs.find((c) => `fixed:${c.uid}` === target)?.name ?? target);
}

/** How a difference (heat-pump rest, main-water extra) is shared: fully tenant, fully landlord, or by key. */
function splitControl(p: Panel, title: string, hint: string, split: Split, onChange: (s: Split) => Promise<unknown>) {
  const tenant = Number(split.tenant_units), total = Number(split.total_units);
  const now = total > 0 && tenant >= total ? "Voll Mieter" : tenant <= 0 ? "Voll Vermieter" : `Mieter ${plain(split.tenant_units)} von ${plain(split.total_units)}`;
  return html`<div class="stack" style="gap:8px"><div><h3>${title}</h3><p class="small muted">${hint}</p></div>
    <div class="row" style="flex-wrap:wrap;gap:8px"><span class="num grow">${now}</span>
      <button class="btn quiet sm" @click=${() => onChange({ tenant_units: "1", total_units: "1" })}>Voll Mieter</button>
      <button class="btn quiet sm" @click=${() => onChange({ tenant_units: "0", total_units: "1" })}>Voll Vermieter</button>
      <button class="btn quiet sm" @click=${() => p.ask({
        title, text: "Mieter-Einheiten von Einheiten gesamt, zum Beispiel 1 von 2 für die Hälfte.",
        fields: [{ name: "tenant_units", label: "Mieter", type: "number", value: plain(split.tenant_units) }, { name: "total_units", label: "Gesamt", type: "number", value: plain(split.total_units) }],
        submit: (v) => onChange({ tenant_units: v.tenant_units, total_units: v.total_units }),
      })}>Schlüssel …</button></div></div>`;
}

const tenancyFields = (t?: { name: string; lines: string[]; salutation: string } | null): Field[] => [
  { name: "name", label: "Name der Mieter", value: t?.name },
  { name: "lines", label: "Anschrift", type: "lines", value: t?.lines.join("\n") },
  { name: "salutation", label: "Anrede im Brief", value: t?.salutation ?? "Guten Tag," },
];
const tenancyOf = (v: Record<string, string>) => ({ name: v.name, lines: lines(v.lines), salutation: v.salutation });

// ---- setup ----

export const setup = (p: Panel): TemplateResult => html`<section class="card center">
  <h2>Willkommen</h2>
  <p class="muted">Zuerst werden Mieter und der erste Zeitraum eingetragen. Danach kommen Räume und Kosten.</p>
  <button class="btn" @click=${() => p.ask({
    title: "Einrichten",
    fields: [...tenancyFields(), { name: "start_on", label: "Beginn des ersten Zeitraums", type: "date" }, { name: "down_payment", label: "Monatliche Vorauszahlung", type: "money" }],
    submit: (v) => p.act("POST", "/setup", { tenancy: tenancyOf(v), start_on: v.start_on, down_payment: v.down_payment }),
  })}>Einrichten</button>
</section>`;

// ---- overview ----

/** Home Assistant reports every minute, a day without news needs a look. */
const isSilent = (seen: string) => Date.now() - Date.parse(seen) > 24 * 3600_000;

/** One line per room, otherwise many rooms make an endless list. */
function missingRows(missing: string[]): { text: string; readings: number; tenant: boolean }[] {
  const groups = Map.groupBy(missing, (m) => m.match(/^(?:Anfangsstand|Endstand) (.+), [^,]+ (\((?:Mieter|Vermieter)\))$/)?.slice(1).join(" ") ?? m);
  return [...groups].map(([key, list]) => ({
    text: key.replace(/ \((Mieter|Vermieter)\)$/, ""), readings: key === list[0] ? 0 : list.length, tenant: key.endsWith(" (Mieter)"),
  }));
}

export function overview(p: Panel): TemplateResult {
  const s = p.state!;
  const count = s.missing.length;
  const open = s.period!.open;
  const done = (party: string) => {
    const own = s.meters.filter((m) => m.party === party);
    return `${own.filter((m) => m.readings.some((r) => r.kind === "start") && m.readings.some((r) => r.kind === "end")).length} von ${own.length}`;
  };
  const steps = s.meters.length * 2 + 1 + s.costs.length;
  const unset = s.missing.some((m) => m.endsWith("in den Einstellungen"));
  const mine = s.meters.filter((m) => m.party === "landlord" && todo(m, open));
  const chart = heatingChart(s.energy.monthly);
  const state = html`<section class="card"><h2>Stand</h2><div class="list">
        ${row("Zähler der Mieter", done("tenant"))}
        ${row("Eigene Zähler", done("landlord"))}
        ${row("Feste Kosten", `${s.costs.filter(complete).length} von ${s.costs.length}`)}
        ${row("Wasserrechnung", complete(s.water) ? euro(s.water.amount!) : html`<span class="tag todo">${s.water.amount === null ? "Fehlt noch" : "Lückenhaft"}</span>`)}
      </div></section>`;
  return html`
    <section class="card">
      <div class="head"><div class="grow">
        <div class="muted">${count ? (open ? "Noch nicht bereit zur Abrechnung" : `Der Zeitraum läuft noch, Ablesung ab ${date(s.period!.opens_on)}`) : s.period!.ended ? "Bereit zur Abrechnung" : "Alles da, der Zeitraum läuft noch"}</div>
        <h1 style="font-size:30px;margin-top:4px">${count === 0 ? "Alles vollständig" : count === 1 ? open ? "Eine Angabe fehlt" : "Eine Angabe ist noch offen" : `${count} Angaben ${open ? "fehlen" : "sind noch offen"}`}</h1></div>
        ${unset ? html`<button class="btn" @click=${() => p.go("settings")}>Zu den Einstellungen</button>`
          : mine.length ? html`<button class="btn" @click=${() => p.read(mine[0])}>Eigene Zähler ablesen</button>`
          : count === 0 ? html`<button class="btn" @click=${() => p.go("bill")}>Zur Abrechnung</button>` : nothing}
      </div>
      <div class="bar"><span style="width:${count ? Math.max(3, Math.min(97, (1 - count / Math.max(steps, count + 1)) * 100)) : 100}%"></span></div>
    </section>
    ${s.seen.some((x) => isSilent(x.seen)) ? html`<section class="card"><div class="head"><div class="grow"><h2>Stromzähler meldet sich nicht</h2>
      <p class="muted">Seit über einem Tag kommen keine Werte von ${s.seen.filter((x) => isSilent(x.seen)).map((x) => entityName(p.hass.states[x.entity], x.entity)).join(", ")}.</p></div>
      <button class="btn quiet" @click=${() => p.go("settings")}>Einstellungen</button></div></section>` : nothing}
    ${(s.warnings ?? []).map((w) => html`<section class="card"><div class="head"><div class="grow"><h2>Hinweis</h2>
      <p class="muted">${w}</p></div></div></section>`)}
    ${s.holds.map((h) => html`<section class="card">
      <div class="head"><div class="grow"><h2>Unklarer Stromzähler</h2>
        <p class="muted">${sources[h.source] ?? h.source} sprang von ${number(h.last, 1)} auf ${number(h.raw, 1)} kWh (${h.entity}).</p></div>
        <button class="btn quiet" @click=${() => p.ask({
          title: "Wie viel wurde wirklich verbraucht?",
          text: "Danach wird ab dem neuen Zählerstand weitergezählt.",
          fields: [{ name: "kwh", label: "Verbrauch in kWh", type: "number", value: plain(Math.max(0, Number(h.raw) - Number(h.last))) }],
          submit: (v) => p.act("POST", `/holds/${h.id}`, { kwh: v.kwh }),
        })}>Klären</button></div></section>`)}
    ${count ? html`<section class="card"><h2>${open ? "Was noch fehlt" : "Bis zur Abrechnung nötig"}</h2><div class="list two">${missingRows(s.missing).map((m) =>
        html`<div class="row"><span class="grow">${m.text}</span>${m.readings ? html`<span class="tag" aria-label="${m.readings} fehlende Ablesungen" title="Fehlende Ablesungen">${m.readings}</span>` : nothing}<span class="tag ${m.tenant ? "" : "todo"}">${m.tenant ? "Mieter" : "Sie"}</span></div>`)}</div></section>` : nothing}
    <div class="grid2">${state}${chart}</div>
    <div class="grid3">
      <section class="card"><span class="muted">Heizung</span><span class="mid">${kwh(s.energy.heating.kwh)}</span><span class="small muted">${euro(s.energy.heating.cost)}</span></section>
      <section class="card"><span class="muted">Warmwasser, ganzes Haus</span><span class="mid">${kwh(s.energy.hot_water.kwh)}</span><span class="small muted">${euro(s.energy.hot_water.cost)}</span></section>
      ${s.energy.household ? html`<section class="card"><span class="muted">Haushaltsstrom der Mieter</span><span class="mid">${kwh(s.energy.household.kwh)}</span><span class="small muted">${euro(s.energy.household.cost)}</span></section>` : nothing}
      ${s.energy.heating_pump ? html`<section class="card"><span class="muted">Umwälzpumpe</span><span class="mid">${kwh(s.energy.heating_pump.kwh)}</span><span class="small muted">${euro(s.energy.heating_pump.cost)}</span></section>` : nothing}
      ${s.energy.circulation_pump ? html`<section class="card"><span class="muted">Zirkulationspumpe</span><span class="mid">${kwh(s.energy.circulation_pump.kwh)}</span><span class="small muted">${euro(s.energy.circulation_pump.cost)}</span></section>` : nothing}
      ${s.settings.entities.landlord.length ? html`<section class="card"><span class="muted">Eigener Strom</span><span class="mid">${kwh(s.energy.landlord?.kwh ?? 0)}</span></section>` : nothing}
      <section class="card"><div class="row"><span class="muted grow">Vorauszahlung der Mieter</span>${verdictTag(s)}</div><span class="mid">${euro(s.down_payment.current)}</span>${verdict(s, false)}</section>
    </div>`;
}

// ---- rooms ----

/** Whatever was read is either billed once more or dropped. */
const removal = (p: Panel, title: string, read: boolean, path: string, done?: () => void) => p.ask({
  title,
  text: read ? "Es gibt schon Ablesungen. Was soll mit dem Verbrauch dieses Zeitraums passieren?" : "Es gibt noch keine Ablesung. Das lässt sich nicht rückgängig machen.",
  fields: read ? [{ name: "how", label: "Verbrauch", type: "select", options: [["bill", "Noch einmal abrechnen, danach entfernen"], ["now", "Nicht abrechnen, sofort entfernen"]] }] : [],
  confirm: "Entfernen",
  submit: async (v) => {
    await p.act("DELETE", v.how === "now" ? `${path}?now=true` : path);
    done?.();
  },
});
const removeRoom = (p: Panel, r: Room) =>
  removal(p, `${r.name} entfernen?`, p.state!.meters.some((m) => m.room_id === r.id && m.readings.length), `/rooms/${r.id}`, () => (p.room = null));

function roomEditor(p: Panel, r: Room): TemplateResult {
  const meters = p.state!.meters.filter((m) => m.room_id === r.id);
  const size = (m?: Meter): Field[] => [
    { name: "digits", label: "Stellen vor dem Komma", type: "number", value: String(m?.digits ?? 5) },
    { name: "decimals", label: "Stellen nach dem Komma", type: "number", value: String(m?.decimals ?? 3) },
  ];
  const mains = p.state!.meters.filter((x) => x.main);
  const mainOptions: [string, string][] = [["", "Keinem"], ...mains.map((x) => [String(x.id), x.name || "Hauptwasserzähler"] as [string, string])];
  const details = (m?: Meter): Field[] => [
    { name: "name", label: "Bezeichnung, zum Beispiel Waschmaschine (freiwillig)", value: m?.name, optional: true }, ...size(m),
    ...(mains.length ? [{ name: "main_id", label: "Gehört zu Hauptzähler", type: "select" as const, value: String(m?.main_id ?? (mains.length === 1 ? mains[0].id : "")), options: mainOptions }] : []),
  ];
  const int = (v: Record<string, string>) => ({ digits: Math.round(Number(v.digits)), decimals: Math.round(Number(v.decimals)), main_id: v.main_id ? Number(v.main_id) : null });
  const meter = (m: Meter) => html`<div class="row" style="flex-wrap:wrap"><span class="dot ${m.water}"></span>
    <div class="grow" style="min-width:140px">${m.label}<div class="small muted">${m.retired ? "Wird nach der nächsten Abrechnung entfernt" : `${m.digits} Stellen vor, ${m.decimals} nach dem Komma`}</div></div>
    ${m.retired
      ? html`<button class="btn quiet sm" @click=${() => p.run(() => p.act("DELETE", `/meters/${m.id}`))}>Doch behalten</button>`
      : html`
        <button class="btn quiet sm" aria-label="${m.label} bearbeiten" @click=${() => p.ask({ title: `${m.label} in ${r.name}`, fields: details(m), submit: (v) => p.act("PUT", `/meters/${m.id}`, { name: v.name, ...int(v) }) })}>Bearbeiten</button>
        ${m.readings.length ? html`<button class="btn quiet sm" aria-label="${m.label} getauscht" @click=${() => p.ask({
          title: "Zähler getauscht",
          fields: [{ name: "old_end", label: "Letzter Stand des alten Zählers", type: "meter" }, { name: "new_start", label: "Erster Stand des neuen Zählers", type: "meter", value: "0" }, ...size(m)],
          submit: (v) => p.act("POST", `/meters/${m.id}/swap`, { old_end: v.old_end, new_start: v.new_start, ...int(v) }),
        })}>Getauscht</button>` : nothing}
        <button class="btn quiet sm" aria-label="${m.label} entfernen" @click=${() => removal(p, `${m.label} entfernen?`, m.readings.length > 0, `/meters/${m.id}`)}>Entfernen</button>`}
  </div>`;
  const add = (water: "cold" | "warm", label: string) => html`<button class="btn quiet sm" @click=${() => p.ask({
    title: `${label} in ${r.name}`, fields: details(), confirm: "Hinzufügen",
    submit: (v) => p.act("POST", `/rooms/${r.id}/meters`, { water, name: v.name, ...int(v) }),
  })}>${icon("plus")}${label}</button>`;
  return html`<section class="card" id="room">
    <div class="head"><h2>${r.name} bearbeiten</h2>
      <div class="row" style="flex-wrap:wrap">
      <button class="btn quiet sm" @click=${() => p.ask({ title: "Raum umbenennen", fields: [{ name: "name", label: "Name", value: r.name }], submit: (v) => p.act("PUT", `/rooms/${r.id}`, { ...r, name: v.name }) })}>Umbenennen</button></div></div>
    <div class="list">${meters.length ? meters.map(meter) : html`<p class="muted">Noch kein Zähler</p>`}</div>
    <div class="row end" style="flex-wrap:wrap">${add("cold", "Kaltwasserzähler")}${add("warm", "Warmwasserzähler")}<span class="grow"></span><button class="btn" @click=${() => (p.room = null)}>Fertig</button></div>
  </section>`;
}

export function rooms(p: Panel): TemplateResult {
  const s = p.state!;
  const group = (party: string, title: string) => html`<section class="card"><h2>${title}</h2>
    <div class="list">${s.rooms.filter((r) => r.party === party).map((r) => {
      const meters = s.meters.filter((m) => m.room_id === r.id);
      const count = (w: string) => meters.filter((m) => m.water === w).length;
      const show = (w: string, label: string) => (count(w) ? html`<span class="dot ${w}"></span><span style="margin-right:6px">${count(w) > 1 ? `${count(w)} × ` : ""}${label}</span>` : nothing);
      return html`<div class="row" style="flex-wrap:wrap"><div class="grow" style="min-width:120px"><div class="num" style="white-space:normal">${r.name}</div><div class="row small muted" style="gap:6px;flex-wrap:wrap">
        ${r.retired ? "Wird nach der nächsten Abrechnung entfernt" : html`${show("cold", "Kalt")}${show("warm", "Warm")}${meters.length ? nothing : "Noch kein Zähler"}`}</div></div>
        ${r.retired
          ? html`<button class="btn quiet sm" aria-label="${r.name} doch behalten" @click=${() => p.run(() => p.act("POST", `/rooms/${r.id}/keep`))}>Doch behalten</button>`
          : html`<button class="btn quiet sm" aria-label="${r.name} bearbeiten" @click=${() => p.editRoom(r.id)}>Bearbeiten</button>
            <button class="btn quiet sm" aria-label="${r.name} entfernen" @click=${() => removeRoom(p, r)}>Entfernen</button>`}</div>`;
    })}${s.rooms.some((r) => r.party === party) ? nothing : html`<p class="muted">Noch kein Raum</p>`}</div></section>`;
  const edited = s.rooms.find((r) => r.id === p.room && !r.retired);
  return html`
    <div class="row end"><button class="btn" @click=${() => p.ask({
      title: "Raum hinzufügen",
      fields: [{ name: "name", label: "Name" }, { name: "party", label: "Gehört zu", type: "select", options: [["tenant", "Mieter"], ["landlord", "Vermieter"]] },
        { name: "cold", label: "Kaltwasserzähler", type: "select", value: "1", options: ["0", "1", "2", "3", "4"].map((n) => [n, n]) },
        { name: "warm", label: "Warmwasserzähler", type: "select", value: "1", options: ["0", "1", "2", "3", "4"].map((n) => [n, n]) }],
      submit: async (v) => { const r = await p.act<{ id: number }>("POST", "/rooms", { name: v.name, party: v.party, position: s.rooms.length, cold: Number(v.cold), warm: Number(v.warm) }); p.editRoom(r.id); },
    })}>${icon("plus")}Raum hinzufügen</button></div>
    <div class="grid2">${group("tenant", "Räume der Mieter")}${group("landlord", "Eigene Räume")}</div>
    ${edited ? roomEditor(p, edited) : nothing}`;
}

// ---- costs ----

/** Every day of the period has an invoice. */
const complete = (b: Billed) => b.amount !== null && !b.gaps.length;


/** Fields of a new amount: from when, how often it is billed, how much. */
const rateFields = (from: string, last?: { every: number; amount: string }): Field[] => [
  { name: "from_on", label: "Gilt ab", type: "date", value: from },
  { name: "every", label: "Abgerechnet", type: "select", value: String(last?.every ?? 12), options: intervals },
  { name: "amount", label: "Betrag je Abrechnung, ganzes Haus", type: "money", value: amount(last?.amount) },
];

/** One cost as a line of the table: what it is, what holds now, what it makes in the period, the tenants' part.
 * Earlier amounts fold away under "Verlauf". Each amount holds until a new one is entered, also in the next periods. */
function costLine(p: Panel, name: string, detail: string, b: Billed, cost: Cost | null, tenant: string | null, edit?: () => void): TemplateResult {
  const s = p.state!;
  const period = s.period!;
  const sorted = [...b.rates].sort((x, y) => y.from_on.localeCompare(x.from_on));
  const now = sorted.find((r) => r.from_on <= s.today) ?? sorted.at(-1);
  const coming = sorted.filter((r) => r.from_on > s.today);
  const add = () => p.ask({
    title: `${name}: neuer Betrag`,
    text: "Gilt ab diesem Tag, bis Sie einen neuen Betrag eintragen. Auch in den folgenden Zeiträumen.",
    fields: rateFields(sorted.length ? firstOfMonth(s.today, 1) : period.start_on, sorted[0]),
    submit: (v) => p.act("POST", "/rates", { cost_id: cost?.id ?? null, from_on: v.from_on, every: Number(v.every), amount: v.amount }),
  });
  const removable = (from: string) => from >= period.start_on || sorted.length === 1;
  return html`<div class="line">
    <div class="cell"><span class="num">${name}</span><span class="small muted">${detail}</span></div>
    <div class="cell">${now
      ? html`<span class="num">${euro(now.amount)} <span class="muted">${interval(now.every)}</span></span>
        <span class="small muted">${now.from_on > s.today ? "ab" : "seit"} ${short(now.from_on)}${coming.length && now.from_on <= s.today ? html` · <span class="accent">ab ${short(coming.at(-1)!.from_on)} ${euro(coming.at(-1)!.amount)}</span>` : nothing}</span>`
      : html`<span><span class="tag todo">Fehlt noch</span></span>`}</div>
    <div class="cell r">${b.amount === null ? html`<span class="muted">–</span>` : html`<span class="num">${euro(b.amount)}</span>`}
      ${b.gaps.length && b.amount !== null ? html`<span class="tag todo">bis ${short(b.gaps[0][1])} fehlt</span>` : nothing}</div>
    <div class="cell r">${tenant === null ? html`<span class="small muted">nach Verbrauch</span>` : html`<span class="num">${tenant}</span>`}</div>
    <div class="cell actions">
      <button class="btn quiet sm" aria-label="${name}: neuer Betrag" @click=${add}>${icon("plus")}Betrag</button>
      ${edit ? html`<button class="btn quiet sm" aria-label="${name} bearbeiten" @click=${edit}>Bearbeiten</button>` : nothing}</div>
    ${sorted.length > 1 ? html`<details class="history"><summary class="small muted">Verlauf, ${sorted.length} Beträge</summary>
      <div class="list small capped">${sorted.map((r) => html`<div class="row"><span class="grow muted">Ab ${short(r.from_on)}</span>
        <span class="num">${euro(r.amount)} ${interval(r.every)}</span>
        ${removable(r.from_on) ? html`<button class="btn quiet sm" aria-label="Betrag ab ${short(r.from_on)} entfernen" @click=${() => p.run(() => p.act("DELETE", `/rates/${r.id}`))}>Entfernen</button>` : nothing}</div>`)}</div>
    </details>` : nothing}
  </div>`;
}

/** Electricity meters without Home Assistant, with their price. */
/** Electricity meters read by hand: their kWh readings belong with the other readings, not the costs. */
export function energyReadings(p: Panel): TemplateResult | typeof nothing {
  const s = p.state!;
  const period = s.period!;
  const manual = s.settings.entities.manual;
  if (!manual.length) return nothing;
  const enter = (source: Source, kind: "start" | "interim" | "end", title: string, value?: string, day?: string) => p.ask({
    title: `${sources[source]}: ${title}`,
    fields: [
      ...(kind === "interim" ? [{ name: "day", label: "Abgelesen am Morgen des", type: "date" as const, value: day }] : []),
      { name: "value", label: "Zählerstand in kWh", type: "number", value: plain(value) },
    ],
    submit: (v) => p.act("POST", "/energy-readings", { source, kind, day: kind === "interim" ? v.day : null, value: v.value }),
  });
  const meter = (source: Source) => {
    const own = s.energy_readings.filter((r) => r.source === source);
    const edge = (kind: "start" | "end", title: string) => {
      const r = own.find((x) => x.kind === kind);
      return html`<div class="row"><span class="grow muted">${title}</span>
        ${r ? html`<span class="num">${number(r.value, 1)} kWh</span>` : html`<span class="tag todo">Fehlt noch</span>`}
        ${r?.carried ? html`<span class="small muted">Aus der letzten Abrechnung</span>`
          : html`<button class="btn quiet sm" aria-label="${sources[source]} ${title}" @click=${() => enter(source, kind, title, r?.value)}>${r ? "Ändern" : "Eintragen"}</button>`}</div>`;
    };
    // newest first, long histories scroll
    return html`<div class="stack meter-card"><h3>${sources[source]}</h3><div class="list small capped">
      ${edge("end", `Stand am Ende des ${date(period.end_on)}`)}
      ${own.filter((r) => r.kind === "interim").sort((a, b) => b.day!.localeCompare(a.day!)).map((r) => html`<div class="row"><span class="grow muted">Zwischenstand ${date(r.day!)}</span><span class="num">${number(r.value, 1)} kWh</span>
        <button class="btn quiet sm" aria-label="Zwischenstand ${date(r.day!)} entfernen" @click=${() => p.run(() => p.act("DELETE", `/energy-readings/${r.id}`))}>Entfernen</button></div>`)}
      ${edge("start", `Stand am ${date(period.start_on)}`)}
    </div>
    <div class="row"><button class="btn quiet sm" @click=${() => enter(source, "interim", "Zwischenstand", undefined, s.today)}>${icon("plus")}Zwischenstand</button></div></div>`;
  };
  return html`<section class="card">
    <h2>Abgelesene Stromzähler</h2>
    <p class="small muted">Der Verbrauch zwischen zwei Ablesungen wird gleichmäßig auf die Tage verteilt.</p>
    <div class="grid2">${manual.filter((m) => m !== "landlord").map(meter)}</div>
  </section>`;
}

/** The price per kWh for the hand-read electricity: entered by hand, or kept from an entity. */
function energyPrice(p: Panel): TemplateResult | typeof nothing {
  const s = p.state!;
  const period = s.period!;
  const e = s.settings.entities;
  if (e.price_off || !e.manual.length) return nothing;
  const prices = [...s.prices].reverse();
  // one price for everything: once it comes from an entity, the service keeps the history itself
  const auto = e.price !== "";
  return html`<div class="stack" style="gap:8px;margin-top:20px;border-top:1px solid var(--line);padding-top:16px">
    <div class="head"><h2>Strompreis</h2>${auto ? nothing : html`<button class="btn quiet sm" @click=${() => p.ask({
      title: "Strompreis",
      text: "Gilt für den abgelesenen Verbrauch ab diesem Tag. Zwischenstände am Tag einer Preisänderung machen die Aufteilung genauer.",
      fields: [{ name: "from_on", label: "Gilt ab", type: "date", value: prices.length ? s.today : period.start_on }, { name: "price", label: "Preis pro kWh in Euro, zum Beispiel 0,32", type: "number" }],
      submit: (v) => p.act("PUT", "/prices", v),
    })}>${icon("plus")}Strompreis</button>`}</div>
    <p class="small muted">${auto
      ? "Der Strompreis kommt aus Home Assistant und wird automatisch gepflegt. Ein neuer Wert gilt ab dem Tag der Änderung."
      : "Preis pro kWh für den abgelesenen Strom; ein Betrag gilt bis zur nächsten Änderung."}</p>
    <div class="list small capped">${prices.length ? prices.map((x) => html`<div class="row"><span class="grow muted">Ab ${date(x.from)}</span><span class="num">${number(x.price, 4)} €/kWh</span>
      ${!auto && x.from >= period.start_on ? html`<button class="btn quiet sm" aria-label="Preis ab ${date(x.from)} entfernen" @click=${() => p.run(() => p.act("DELETE", `/prices/${x.from}`))}>Entfernen</button>` : nothing}</div>`)
      : html`<div class="row"><span class="grow">Strompreis</span>${auto ? html`<span class="small muted">Wird nach der nächsten Messung übernommen</span>` : html`<span class="tag todo">Fehlt noch</span>`}</div>`}</div>
  </div>`;
}

// the usual keys of the Betriebskostenverordnung, plus whatever was typed before
const keys = ["Wohnfläche m²", "Nutzfläche m²", "Personen", "Wohneinheiten", "Miteigentumsanteile", "Verbrauch", "Gleiche Teile", "Prozent"];

export function costs(p: Panel): TemplateResult {
  const s = p.state!;
  const period = s.period!;
  const body = { end_on: period.end_on, paid_override: period.paid_override ?? null };
  const costForm = (c?: Cost) => p.ask({
    title: c ? c.name : "Neue Kostenart",
    fields: [
      { name: "name", label: "Kostenart", value: c?.name },
      { name: "key", label: "Verteilt nach", value: c?.key ?? "Wohnfläche m²", suggest: [...new Set([...keys, ...s.costs.map((x) => x.key)])] },
      { name: "tenant_units", label: "Anteil der Mieter", type: "number", value: plain(c?.tenant_units) },
      { name: "total_units", label: "Gesamt", type: "number", value: plain(c?.total_units) },
      // a new cost gets its first amount right away, later ones come with "Neuer Betrag"
      ...(c ? [] : rateFields(period.start_on).map((f) => ({ ...f, optional: f.name === "amount" }))),
    ],
    remove: c && c.deletable !== false ? () => p.act("DELETE", `/costs/${c.id}`) : undefined,
    submit: async (v) => {
      const units = { name: v.name, key: v.key, tenant_units: v.tenant_units, total_units: v.total_units };
      if (c) return p.act("PUT", `/costs/${c.id}`, units);
      const created = await p.act<{ id: number }>("POST", "/costs", units);
      if (v.amount) await p.act("POST", "/rates", { cost_id: created.id, from_on: v.from_on, every: Number(v.every), amount: v.amount });
    },
  });
  const payments = [...(s.down_payment.all ?? [])].sort((a, b) => b.from.localeCompare(a.from));
  const inline = (event: SubmitEvent, act: (value: (name: string) => string) => Promise<unknown>) => {
    event.preventDefault();
    const data = new FormData(event.target as HTMLFormElement);
    void p.run(() => act((name) => String(data.get(name) ?? "")));
  };
  const money = (text: string) => {
    const value = parse(text);
    if (value === null || Number(value) < 0) throw new Error("Bitte einen Betrag eintragen.");
    return value;
  };
  return html`
    <div class="grid2">
      <div class="stack">
      <section class="card"><h2>Zeitraum</h2>
        <form class="row" style="align-items:end" @submit=${(e: SubmitEvent) => inline(e, (v) => p.act("PUT", "/period", { ...body, end_on: v("end_on") }))}>
          <label class="field grow">Letzter Tag<input name="end_on" type="date" required .value=${period.end_on}></label><button class="btn quiet">Speichern</button></form>
        <p class="small muted">Höchstens zwölf Monate. Bei einem Auszug auf den letzten Miettag legen.</p>
      </section>
      </div>
      <section class="card">
        <div class="row"><h2 class="grow">Vorauszahlung der Mieter</h2>${verdictTag(s)}</div>
        <div>${verdict(s, true)}</div>
        <form class="row" style="align-items:end;flex-wrap:wrap" @submit=${(e: SubmitEvent) => inline(e, (v) => p.act("PUT", "/down-payments", { amount: money(v("amount")), month: `${v("from").slice(0, 8)}01` }))}>
          <label class="field grow" style="min-width:110px">Monatlich<input name="amount" inputmode="decimal" .value=${amount(s.down_payment.current)}></label>
          <label class="field grow" style="min-width:150px">Gilt ab<input name="from" type="date" required min=${firstOfMonth(period.start_on, 0)} .value=${firstOfMonth(s.today, 1)} @change=${snapToMonth}></label>
          <button class="btn quiet">Speichern</button></form>
        <div class="list small capped">${payments.slice(0, 2).map((x) => row(html`<span class="muted">Ab ${month(x.from)}</span>`, euro(x.amount)))}</div>
      </section>
    </div>
    <section class="card">
      <div class="head"><div><h2>Kosten</h2><p class="small muted" style="margin-top:4px">Ein Betrag gilt, bis ein neuer eingetragen wird.</p></div>
        <button class="btn quiet sm" @click=${() => costForm()}>${icon("plus")}Kostenart</button></div>
      <div class="costs">
        <div class="line heading"><div class="cell">Kostenart</div><div class="cell">Aktueller Betrag</div><div class="cell r">Im Zeitraum</div><div class="cell r">Mieter</div><div class="cell"></div></div>
        ${costLine(p, "Wasser und Abwasser", "Nach gemessenem Wasser", s.water, null, null)}
        ${s.costs.map((c) => costLine(p, c.name, `${c.key}: ${plain(c.tenant_units)} von ${plain(c.total_units)}`, c, c,
          c.amount === null ? "–" : euro((Number(c.amount) * Number(c.tenant_units)) / Number(c.total_units)), () => costForm(c)))}
      </div>
      ${s.costs.length ? nothing : html`<p class="small muted">Weitere Kostenarten, zum Beispiel Grundsteuer, Versicherung oder Müllabfuhr.</p>`}
      ${energyPrice(p)}
    </section>
    <div class="grid2">
      <section class="card">
        <div class="head"><h2>Korrekturen</h2><button class="btn quiet sm" @click=${() => p.ask({
          title: "Korrektur",
          text: "Passt eine Kostenart an, z.B. Verbrauch den Home Assistant nicht gemessen hat oder eine Rückzahlung (negativer Betrag). Erscheint in der Abrechnung.",
          fields: correctionFields({}, s.costs),
          rebuild: (v) => correctionFields(v, s.costs),
          submit: (v) => p.act("POST", "/corrections", v),
        })}>${icon("plus")}Korrektur</button></div>
        ${s.corrections.length ? html`<div class="list">${s.corrections.map((c) => html`<div class="row"><div class="grow">${correctionName(s.costs, c.target)}: ${c.note}<div class="small muted">${Number(c.kwh) ? html`${kwh(c.kwh)}, ` : nothing}${euro(c.cost)}</div></div>
          <button class="btn quiet sm" @click=${() => p.run(() => p.act("DELETE", `/corrections/${c.id}`))}>Entfernen</button></div>`)}</div>` : html`<p class="muted">Keine</p>`}
      </section>
    </div>`;
}

// ---- settings ----

type Input = { source: Source; title: string; hint: string };
const household: Input[] = [
  { source: "household", title: "Haushaltsstrom der Mieter", hint: "Nur, wenn Sie den Mietern Strom weiterverkaufen. Wird voll berechnet." },
  { source: "landlord", title: "Eigener Haushaltsstrom", hint: "Wird nur angezeigt." },
];
const heatPump: Input[] = [
  { source: "pump", title: "Gesamtzähler", hint: "Optional. Vorgeschalteter Zähler für den Gesamtverbrauch der Wärmepumpe. Der Rest nach Heizung, Warmwasser und Pumpen wird unten zugeordnet." },
  { source: "heating", title: "Heizung", hint: "Strom, den die Wärmepumpe zum Heizen der Mietwohnung braucht. Wird voll berechnet." },
  { source: "hot_water", title: "Warmwasser", hint: "Strom für das Warmwasser des ganzen Hauses. Wird nach Verbrauch aufgeteilt." },
  { source: "heating_pump", title: "Umwälzpumpe", hint: "Optional. Pumpe im Heizkreis. Zählt zur Heizung." },
  { source: "circulation_pump", title: "Zirkulationspumpe", hint: "Optional. Hält das Warmwasser in Bewegung. Zählt zum Warmwasser." },
];
const inputs = [...heatPump, ...household];

type Mode = "ha" | "hand" | "off";
const modeNames: Record<Mode, string> = { ha: "Home Assistant", hand: "Von Hand", off: "Aus" };

/** One setting row: where its value comes from and how to change that. The price is one of them. */
interface Row {
  title: string;
  hint: string;
  /** Entities in use now, read fresh. */
  ids: (e: Entities) => string[];
  hand: (e: Entities) => boolean;
  /** The change that leaves exactly these entities and this hand state. */
  change: (e: Entities, ids: string[], hand: boolean) => Partial<Entities>;
  picker: { hint: string; accept: (x: HassEntity) => boolean; first?: (x: HassEntity) => boolean; multiple: boolean };
  text: { hand: string; off: string };
  missing?: boolean;
  warning?: string;
  seen?: (id: string) => string | undefined;
}

export function settings(p: Panel): TemplateResult {
  const s = p.state!;
  const e = s.settings.entities;
  const fresh = () => p.state!.settings.entities;
  const save = (change: Partial<Entities>) => p.act("PUT", "/entities", { ...fresh(), ...change });
  const manual = (source: Source) => e.manual.includes(source);
  const entityLine = (id: string, seen?: string) => {
    const state = p.hass.states[id];
    return html`<div class="row" style="flex-wrap:wrap"><div class="grow" style="min-width:150px">${entityName(state, id)}<div class="small muted">${id}</div>
        ${seen !== undefined && isSilent(seen) ? html`<div class="small bad">Zuletzt gemeldet am ${date(seen.slice(0, 10))}</div>` : nothing}</div>
      <span class="num ${state ? "" : "bad"}">${entityValue(state)}</span></div>`;
  };
  // entities of every row, so none is counted twice
  const everyId = (x: Entities) => [...inputs.flatMap((i) => x[i.source]), ...(x.price ? [x.price] : [])];

  // every row the same: the switch, below it what that means right now
  const setting = (r: Row) => {
    const ids = r.ids(e);
    const mode: Mode = ids.length ? "ha" : r.hand(e) ? "hand" : "off";
    const pick = (adding: boolean) => p.choose({
      title: r.title, hint: r.picker.hint, accept: r.picker.accept, first: r.picker.first, multiple: adding && r.picker.multiple,
      taken: everyId(fresh()).filter((id) => !r.ids(fresh()).includes(id)),
      chosen: adding ? () => r.ids(fresh()) : undefined,
      remove: adding ? (id) => save(r.change(fresh(), r.ids(fresh()).filter((x) => x !== id), false)) : undefined,
      // one save: the entity in, the hand reading out
      submit: (id) => save(r.change(fresh(), r.picker.multiple && adding ? [...r.ids(fresh()), id] : [id], false)),
    });
    const to = (m: Mode) => {
      if (m === "ha") return pick(false);
      const change = r.change(fresh(), [], m === "hand");
      if (mode !== "ha") return p.run(() => save(change));
      return p.ask({
        title: `${r.title}: Home Assistant nicht mehr verwenden?`,
        text: "Der bisherige Verbrauch bleibt in der Abrechnung. Neues wird nicht mehr aus Home Assistant übernommen.",
        fields: [], confirm: "Umstellen", submit: () => save(change),
      });
    };
    const body = mode === "ha"
      ? html`${ids.map((id) => entityLine(id, r.seen?.(id)))}
        <div class="row end"><button class="btn quiet sm" @click=${() => pick(true)}>Ändern</button></div>`
      : html`<p class="small muted">${mode === "hand" ? r.text.hand : r.text.off}</p>`;
    return html`<div class="setting">
      <div><div class="row"><h2>${r.title}</h2>${r.missing ? html`<span class="tag todo">Fehlt noch</span>` : nothing}</div><p class="small muted" style="margin-top:4px">${r.hint}</p></div>
      <div class="stack" style="gap:8px">
        <div class="seg" role="group" aria-label=${r.title}>${(["ha", "hand", "off"] as Mode[]).map((m) => html`<button aria-pressed=${mode === m} @click=${() => (mode === m ? undefined : to(m))}>${modeNames[m]}</button>`)}</div>
        ${body}
        ${r.warning ? html`<p class="small bad">${r.warning}</p>` : nothing}
      </div></div>`;
  };

  const meterHint = "Stromzähler, der immer weiter zählt. Gezählt wird ab jetzt. Mehrere Zähler werden addiert.";
  const meter = ({ source, title, hint }: Input) => setting({
    title, hint,
    ids: (x) => x[source],
    hand: (x) => x.manual.includes(source),
    change: (x, ids, hand) => ({ [source]: ids, manual: [...x.manual.filter((m) => m !== source), ...(hand ? [source] : [])] }),
    picker: { hint: meterHint, accept: isMeter, multiple: true },
    text: { hand: `Zählerstände unter Ablesung${e.price ? "" : ", Preis unter Kosten"}`, off: "Nicht erfasst" },
    seen: (id) => s.seen.find((x) => x.source === source && x.entity === id)?.seen,
  });
  const sensors = inputs.some((i) => e[i.source].length > 0);
  const priceRow = setting({
    title: "Strompreis",
    hint: "Der Preis pro kWh für den gesamten Stromverbrauch, egal ob die Zählerstände aus Home Assistant oder von Hand kommen. Ein neuer Wert gilt ab dem Tag der Änderung.",
    ids: (x) => (x.price ? [x.price] : []),
    hand: (x) => !x.price_off,
    change: (_, ids, hand) => ({ price: ids[0] ?? "", price_off: !ids.length && !hand }),
    picker: { hint: "Preis pro Kilowattstunde, zum Beispiel in €/kWh oder ct/kWh.", accept: isPrice, first: likelyPrice, multiple: false },
    text: { hand: "Preis unter Kosten", off: "Ohne Preis werden keine Stromkosten berechnet." },
    missing: s.missing.includes("Strompreis in den Einstellungen"),
    warning: !e.price && sensors ? "Zähler aus Home Assistant brauchen den Preis aus Home Assistant." : undefined,
  });
  const withPump = e.pump.length > 0 || manual("pump");
  const l = s.settings.landlord;
  const t = s.tenancy;
  const person = (name: string, address: string[], extra: unknown) => html`<div class="grow">${name
    ? html`<div>${name}</div><div class="small muted">${address.join(", ")}</div>${extra ? html`<div class="small muted">${extra}</div>` : nothing}`
    : html`<span class="tag todo">Fehlt noch</span>`}</div>`;
  return html`
    <div class="grid2">
      <section class="card"><h2>Vermieter</h2>
        ${person(l.name, l.lines, l.iban ? `IBAN ${l.iban}` : "")}
        <div class="row"><button class="btn quiet sm" @click=${() => p.ask({
          title: "Absender und Bankverbindung",
          fields: [{ name: "name", label: "Name", value: l.name }, { name: "lines", label: "Anschrift", type: "lines", value: l.lines.join("\n") }, { name: "iban", label: "IBAN", value: l.iban }],
          submit: (v) => p.act("PUT", "/settings", { landlord: { name: v.name, lines: lines(v.lines), iban: v.iban } }),
        })}>Bearbeiten</button></div>
      </section>
      ${t ? html`<section class="card"><h2>Mieter</h2>
        ${person(t.name, t.lines, `Anrede: ${t.salutation}`)}
        <div class="row" style="flex-wrap:wrap"><button class="btn quiet sm" @click=${() => p.ask({ title: "Mieter", fields: tenancyFields(t), submit: (v) => p.act("PUT", "/tenancy", tenancyOf(v)) })}>Bearbeiten</button>
          <button class="btn quiet sm" @click=${() => p.ask({
            title: "Mieterwechsel",
            text: "Geht erst, wenn die bisherigen Mieter abgerechnet sind. Die neuen Mieter sehen keine alten Abrechnungen und Fotos. Bitte auch die Zugänge zu Home Assistant ändern.",
            fields: [...tenancyFields(), { name: "down_payment", label: "Monatliche Vorauszahlung", type: "money" }],
            submit: (v) => p.act("POST", "/tenancy", { tenancy: tenancyOf(v), down_payment: v.down_payment }),
          })}>Mieterwechsel</button></div>
      </section>` : nothing}
    </div>
    <section class="card"><h2>Strom</h2><div class="list">${priceRow}${household.map(meter)}</div></section>
    <section class="card"><h2>Wärmepumpe</h2><div class="list">${heatPump.map(meter)}</div>
      ${withPump ? html`<div style="border-top:1px solid var(--line);padding-top:12px">${splitControl(p, "Rest des Gesamtzählers",
        "Was nach Heizung, Warmwasser und Pumpen übrig bleibt, zum Beispiel Standby. Wem der Rest zugerechnet wird.",
        s.settings.pump_split, (pump_split) => p.act("PUT", "/splits", { pump_split }))}</div>` : nothing}
    </section>
    ${mainMeters(p)}
    <section class="card" style="border:1px solid var(--bad, #c92a2a)">
      <h2 style="color:var(--bad, #c92a2a)">Gefahrenzone</h2>
      <p class="small muted">Archiviert alle Fotos und PDFs als ZIP in WebDAV und setzt danach das ganze System auf einen leeren Zustand zurück. Alle Mieterdaten werden gelöscht. Das lässt sich nicht rückgängig machen.</p>
      <button class="btn" style="background:var(--bad, #c92a2a);color:#fff" @click=${() => p.ask({
        title: "System archivieren und zurücksetzen?",
        text: `Alle Daten werden gelöscht und das System zurückgesetzt. Zur Bestätigung den genauen Namen der Mieter eingeben: ${s.tenancy?.name ?? ""}`,
        fields: [{ name: "confirm", label: "Name der Mieter" }],
        confirm: "Unwiderruflich zurücksetzen",
        submit: (v) => p.startReset(v.confirm),
      })}>System zurücksetzen</button>
    </section>`;
}

/** Main water meters: configured here (entity or hand), each with party and its own difference split. */
function mainMeters(p: Panel): TemplateResult {
  const s = p.state!;
  const mains = (s.meters ?? []).filter((m) => m.main);
  const half: Split = { tenant_units: "0", total_units: "1" };
  const form = (m?: Meter) => p.ask({
    title: m ? "Hauptwasserzähler" : "Neuer Hauptwasserzähler",
    text: "Misst den Gesamtbezug. Mit Entity wird der Wert aus Home Assistant gelesen, sonst von Hand/Foto unter Ablesung.",
    fields: [
      { name: "name", label: "Name (freiwillig)", value: m?.name, optional: true },
      { name: "party", label: "Steht bei", type: "select", value: m?.party ?? "tenant", options: [["tenant", "Mieter"], ["landlord", "Vermieter"]] },
      { name: "entity", label: "Home-Assistant-Entity (leer = Handeingabe)", value: m?.entity ?? "", optional: true },
      { name: "digits", label: "Stellen vor dem Komma", type: "number", value: String(m?.digits ?? 6) },
      { name: "decimals", label: "Stellen nach dem Komma", type: "number", value: String(m?.decimals ?? 3) },
    ],
    remove: m ? () => p.act("DELETE", `/main-meters/${m.id}`) : undefined,
    submit: (v) => p.act(m ? "PUT" : "POST", m ? `/main-meters/${m.id}` : "/main-meters", {
      name: v.name, party: v.party, entity: v.entity, split: m?.main_split ?? half,
      digits: Math.round(Number(v.digits)), decimals: Math.round(Number(v.decimals)),
    }),
  });
  const save = (m: Meter, split: Split) => p.act("PUT", `/main-meters/${m.id}`, { name: m.name, party: m.party, entity: m.entity ?? "", split, digits: m.digits, decimals: m.decimals });
  return html`<section class="card">
    <div class="head"><h2>Hauptwasserzähler</h2><button class="btn quiet sm" @click=${() => form()}>${icon("plus")}Hauptwasserzähler</button></div>
    <p class="small muted">Ordne die Einzelzähler in den Räumen einem Hauptzähler zu. Die Differenz wird nach dem Schlüssel verteilt.</p>
    ${mains.length ? mains.map((m) => html`<div class="stack" style="gap:8px;border-top:1px solid var(--line);padding-top:12px">
      <div class="row"><div class="grow">${m.name || "Hauptwasserzähler"}<div class="small muted">${m.party === "tenant" ? "Bei den Mietern" : "Beim Vermieter"} · ${m.entity ? `aus ${m.entity}` : "Handeingabe"}</div></div>
        <button class="btn quiet sm" @click=${() => form(m)}>Bearbeiten</button></div>
      ${splitControl(p, "Differenz", "Wem die Differenz zu den Einzelzählern zugerechnet wird.", m.main_split ?? half, (split) => save(m, split))}
    </div>`) : html`<p class="muted">Keiner</p>`}
  </section>`;
}

// ---- bill ----

export function bill(p: Panel): TemplateResult {
  const s = p.state!;
  const period = s.period!;
  const figures = s.preview?.figures;
  if (!figures) {
    return html`<section class="card center"><h2>${s.preview?.error ? "Abrechnung nicht möglich" : "Noch nicht vollständig"}</h2>
      <p class="muted">${s.preview?.error ?? (s.missing.length === 1 ? "Eine Angabe fehlt noch." : `${s.missing.length} Angaben fehlen noch.`)}</p>
      <button class="btn" @click=${() => p.go("overview")}>Zur Übersicht</button></section>`;
  }
  const defaults = { amount: amount(s.preview!.suggestion), from: firstOfMonth(s.today, 1) };
  const values = () => {
    const form = p.renderRoot.querySelector<HTMLFormElement>("#payment")!;
    const data = new FormData(form);
    const amount = parse(String(data.get("amount")));
    const from = String(data.get("from"));
    if (amount === null || Number(amount) < 0) throw new Error("Bitte die neue Vorauszahlung eintragen.");
    if (!/^\d{4}-\d{2}-\d{2}$/.test(from)) throw new Error("Bitte das Datum eintragen, ab dem die neue Vorauszahlung gilt.");
    return { period: period.id, down_payment: amount, from: `${from.slice(0, 8)}01` };
  };
  return html`
    <section class="card"><div class="head">
      <div><span class="tag ok">Alles vollständig</span><p class="muted" style="margin:12px 0 4px">${balance(figures, false)}</p><span class="big">${euro(Math.abs(Number(figures.balance)))}</span></div>
      <div class="list grow" style="max-width:320px;min-width:240px">${row(html`<span class="muted">Kosten</span>`, euro(figures.total))}${row(html`<span class="muted">Vorauszahlungen</span>`, euro(figures.paid))}</div>
    </div></section>
    <div class="grid2">
      <section class="card"><h2>Kosten der Mieter</h2><div class="list">${figures.lines.map((l) => row(l.name, euro(l.share)))}</div>
        ${differences(figures)}
        <button class="btn quiet sm" @click=${() => p.ask({
          title: "Tatsächlich gezahlt",
          text: "Nur nötig, wenn die Mieter mehr oder weniger als vereinbart gezahlt haben. Leer gilt die vereinbarte Summe.",
          fields: [{ name: "paid", label: "Summe der Vorauszahlungen", type: "money", value: amount(period.paid_override), optional: true }],
          submit: (v) => p.act("PUT", "/period", { end_on: period.end_on, paid_override: v.paid || null }),
        })}>Vorauszahlungen anpassen</button></section>
      <div class="stack">
        <section class="card"><h2>Neue Vorauszahlung</h2>
          <form id="payment" class="row" style="flex-wrap:wrap" @submit=${(e: Event) => e.preventDefault()}>
            <label class="field grow" style="min-width:110px">Monatlich<input name="amount" inputmode="decimal" value=${defaults.amount}></label>
            <label class="field grow" style="min-width:150px">Gilt ab<input name="from" type="date" required min=${defaults.from} value=${defaults.from} @change=${snapToMonth}></label></form>
          <p class="small muted">Vorschlag aus den Kosten dieses Zeitraums: ${euro(s.preview!.suggestion!)}. Bisher ${euro(s.down_payment.current)}. Gilt immer ab Monatsanfang.</p></section>
        <section class="card"><h2>Abrechnung erstellen</h2>
          <p class="muted">${period.ended ? "Schließt diesen Zeitraum und beginnt den nächsten. Das lässt sich nicht rückgängig machen." : "Geht erst, wenn der Zeitraum zu Ende ist. Einen Entwurf gibt es schon jetzt."}</p>
          <button class="btn quiet" ?disabled=${p.busy} @click=${() => p.run(async () => {
            const v = values();
            // shows a mistake here instead of in an empty tab
            await p.api.send("GET", `/bill/draft?${new URLSearchParams({ ...v, period: String(v.period) })}`);
            await p.api.open(`/bill/draft?${new URLSearchParams({ ...v, period: String(v.period) })}`);
          })}>Entwurf als PDF ansehen</button>
          <label class="row" style="gap:8px;margin:8px 0"><input type="checkbox" id="landlord-copy"> <span>Auch eine eigene Übersicht erstellen (nur für Sie, keine Mieter-Abrechnung)</span></label>
          <button class="btn lg" ?disabled=${p.busy || !period.ended} @click=${() => p.run(async () => {
            const v = values();
            const copy = p.renderRoot.querySelector<HTMLInputElement>("#landlord-copy")?.checked ?? false;
            p.ask({
              title: "Abrechnung jetzt erstellen?",
              text: `${balance(figures, false)}: ${euro(Math.abs(Number(figures.balance)))}. Neue Vorauszahlung ab ${month(v.from)}: ${euro(v.down_payment)}. Das lässt sich nicht rückgängig machen.`,
              fields: [], confirm: "Abrechnung erstellen",
              submit: async () => { await p.act("POST", "/bill", { ...v, landlord_copy: copy }); p.go("archive"); },
            });
          })}>Abrechnung erstellen</button></section>
      </div>
    </div>`;
}
