// Tabs of the landlord.

import { html, nothing, type TemplateResult } from "lit";
import { amount, date, euro, firstOfMonth, kwh, month, number, parse, plain, snapToMonth, todo, entityName, entityValue, isMeter, isPrice, likelyPrice, type Cost, type Entities, type Source, type Meter, type Room } from "./lib";
import type { Field, Panel } from "./panel";
import { balance, heatingChart, icon, row } from "./ui";

const lines = (text: string) => text.split("\n").map((l) => l.trim()).filter(Boolean);
const sources: Record<string, string> = { heating: "Heizung", hot_water: "Warmwasser", household: "Haushaltsstrom", landlord: "Eigener Strom" };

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

/** Compares what the tenants pay with what they will probably need. */
function verdict(p: Panel, gauge: boolean): TemplateResult {
  const e = p.state!.estimate;
  if (!e) return html`<p class="small muted">Ob der Betrag passt, zeigt sich nach der ersten Abrechnung.</p>`;
  const current = Number(p.state!.down_payment.current);
  const need = Number(e.monthly);
  const top = Math.max(current, need, 1) * 1.15;
  const text = `Voraussichtlich nötig: ${euro(need)} im Monat`;
  return html`${gauge ? html`<div class="gauge" role="img" aria-label="Vorauszahlung ${euro(current)}, ${text}"><span style="width:${(current / top) * 100}%"></span><i style="left:${(need / top) * 100}%"></i></div>` : nothing}
    <p class="small muted">${text}</p>`;
}
const verdictTag = (p: Panel) => {
  const e = p.state!.estimate;
  if (!e) return nothing;
  const [css, label] = { too_low: ["low", "▼ Zu niedrig"], fits: ["ok", "Passt"], too_high: ["todo", "▲ Zu hoch"] }[e.verdict];
  return html`<span class="tag ${css}">${label}</span>`;
};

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
        ${row("Feste Kosten", `${s.costs.filter((c) => c.amount !== null).length} von ${s.costs.length}`)}
        ${row("Wasserrechnung", s.period!.water_invoice === null || s.period!.water_invoice === undefined ? html`<span class="tag todo">Fehlt noch</span>` : euro(s.period!.water_invoice))}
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
      ${s.settings.entities.landlord.length ? html`<section class="card"><span class="muted">Eigener Strom</span><span class="mid">${kwh(s.energy.landlord?.kwh ?? 0)}</span></section>` : nothing}
      <section class="card"><div class="row"><span class="muted grow">Vorauszahlung der Mieter</span>${verdictTag(p)}</div><span class="mid">${euro(s.down_payment.current)}</span>${verdict(p, false)}</section>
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
  const details = (m?: Meter): Field[] => [
    { name: "name", label: "Bezeichnung, zum Beispiel Waschmaschine (freiwillig)", value: m?.name, optional: true }, ...size(m),
  ];
  const int = (v: Record<string, string>) => ({ digits: Math.round(Number(v.digits)), decimals: Math.round(Number(v.decimals)) });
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
    <div class="row end">${add("cold", "Kaltwasserzähler")}${add("warm", "Warmwasserzähler")}<span class="grow"></span><button class="btn" @click=${() => (p.room = null)}>Fertig</button></div>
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

export function costs(p: Panel): TemplateResult {
  const s = p.state!;
  const period = s.period!;
  const body = { end_on: period.end_on, water_invoice: period.water_invoice ?? null, paid_override: period.paid_override ?? null };
  const costForm = (c?: Cost) => p.ask({
    title: c ? c.name : "Neue Kostenart",
    fields: [
      { name: "name", label: "Kostenart", value: c?.name },
      { name: "amount", label: "Betrag im Zeitraum, ganzes Haus", type: "money", value: amount(c?.amount), optional: true },
      { name: "key", label: "Verteilt nach", value: c?.key ?? "Wohnfläche m²" },
      { name: "tenant_units", label: "Anteil der Mieter", type: "number", value: plain(c?.tenant_units) },
      { name: "total_units", label: "Gesamt", type: "number", value: plain(c?.total_units) },
    ],
    remove: c ? () => p.act("DELETE", `/costs/${c.id}`) : undefined,
    submit: (v) => p.act(c ? "PUT" : "POST", c ? `/costs/${c.id}` : "/costs", { ...v, amount: v.amount || null }),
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
      <section class="card">
        <div class="row"><h2 class="grow">Wasser und Abwasser</h2>${body.water_invoice === null ? html`<span class="tag todo">Fehlt noch</span>` : html`<span class="tag ok">${euro(body.water_invoice)}</span>`}</div>
        <form class="row" style="align-items:end" @submit=${(e: SubmitEvent) => inline(e, (v) => p.act("PUT", "/period", { ...body, water_invoice: v("amount").trim() ? money(v("amount")) : null }))}>
          <label class="field grow">Rechnungsbetrag für das ganze Haus<input name="amount" inputmode="decimal" placeholder="0,00" .value=${amount(body.water_invoice)}></label>
          <button class="btn quiet">Speichern</button></form>
        <p class="small muted">Wird nach gemessenem Wasser aufgeteilt.</p>
      </section>
      <section class="card"><h2>Zeitraum</h2>
        <form class="row" style="align-items:end" @submit=${(e: SubmitEvent) => inline(e, (v) => p.act("PUT", "/period", { ...body, end_on: v("end_on") }))}>
          <label class="field grow">Letzter Tag<input name="end_on" type="date" required .value=${period.end_on}></label><button class="btn quiet">Speichern</button></form>
        <p class="small muted">Höchstens zwölf Monate. Bei einem Auszug auf den letzten Miettag legen.</p>
      </section>
      </div>
      <section class="card">
        <div class="row"><h2 class="grow">Vorauszahlung der Mieter</h2>${verdictTag(p)}</div>
        <div>${verdict(p, true)}</div>
        <form class="row" style="align-items:end;flex-wrap:wrap" @submit=${(e: SubmitEvent) => inline(e, (v) => p.act("PUT", "/down-payments", { amount: money(v("amount")), month: `${v("from").slice(0, 8)}01` }))}>
          <label class="field grow" style="min-width:110px">Monatlich<input name="amount" inputmode="decimal" .value=${amount(s.down_payment.current)}></label>
          <label class="field grow" style="min-width:150px">Gilt ab<input name="from" type="date" required min=${firstOfMonth(period.start_on, 0)} .value=${firstOfMonth(s.today, 1)} @change=${snapToMonth}></label>
          <button class="btn quiet">Speichern</button></form>
        <div class="list small">${payments.slice(0, 2).map((x) => row(html`<span class="muted">Ab ${month(x.from)}</span>`, euro(x.amount)))}</div>
      </section>
    </div>
    <section class="card">
      <div class="head"><h2>Feste Kosten</h2><button class="btn quiet sm" @click=${() => costForm()}>${icon("plus")}Kostenart</button></div>
      ${s.costs.length ? html`<div class="scroll"><table style="min-width:640px">
        <thead><tr><th>Kostenart</th><th>Verteilt nach</th><th>Mieter</th><th>Gesamt</th><th class="r">Betrag</th><th class="r">Anteil Mieter</th><th></th></tr></thead>
        <tbody>${s.costs.map((c) => html`<tr><td class="num">${c.name}</td><td>${c.key}</td><td>${plain(c.tenant_units)}</td><td>${plain(c.total_units)}</td>
          <td class="r">${c.amount === null ? html`<span class="tag todo">Fehlt noch</span>` : euro(c.amount)}</td>
          <td class="r num">${c.amount === null ? "–" : euro((Number(c.amount) * Number(c.tenant_units)) / Number(c.total_units))}</td>
          <td class="r"><button class="btn quiet sm" aria-label="${c.name} bearbeiten" @click=${() => costForm(c)}>Bearbeiten</button></td></tr>`)}</tbody></table></div>`
        : html`<p class="muted">Zum Beispiel Grundsteuer, Versicherung oder Müllabfuhr.</p>`}
    </section>
    <div class="grid2">
      <section class="card">
        <div class="head"><h2>Stromkorrekturen</h2><button class="btn quiet sm" @click=${() => p.ask({
          title: "Stromkorrektur",
          text: "Für Verbrauch, den Home Assistant nicht gemessen hat. Erscheint in der Abrechnung.",
          fields: [
            { name: "source", label: "Für", type: "select", options: [["heating", "Heizung"], ["hot_water", "Warmwasser"], ["household", "Haushaltsstrom"]] },
            { name: "kwh", label: "kWh", type: "number" }, { name: "cost", label: "Kosten", type: "number" }, { name: "note", label: "Grund" },
          ],
          submit: (v) => p.act("POST", "/corrections", v),
        })}>${icon("plus")}Korrektur</button></div>
        ${s.corrections.length ? html`<div class="list">${s.corrections.map((c) => html`<div class="row"><div class="grow">${sources[c.source]}: ${c.note}<div class="small muted">${kwh(c.kwh)}, ${euro(c.cost)}</div></div>
          <button class="btn quiet sm" @click=${() => p.run(() => p.act("DELETE", `/corrections/${c.id}`))}>Entfernen</button></div>`)}</div>` : html`<p class="muted">Keine</p>`}
      </section>
    </div>`;
}

// ---- settings ----

const inputs: { source: Source; title: string; hint: string; needed: boolean }[] = [
  { source: "heating", title: "Heizung", hint: "Strom, den die Wärmepumpe zum Heizen der Mietwohnung braucht. Wird voll berechnet.", needed: true },
  { source: "hot_water", title: "Warmwasser", hint: "Strom für das Warmwasser des ganzen Hauses. Wird nach Verbrauch aufgeteilt.", needed: true },
  { source: "household", title: "Haushaltsstrom der Mieter", hint: "Nur, wenn Sie den Mietern Strom weiterverkaufen. Wird voll berechnet.", needed: false },
  { source: "landlord", title: "Eigener Haushaltsstrom", hint: "Wird nur angezeigt.", needed: false },
];

export function settings(p: Panel): TemplateResult {
  const s = p.state!;
  const e = s.settings.entities;
  const save = (change: Partial<Entities>) => p.act("PUT", "/entities", { ...e, ...change });
  const entity = (id: string, remove: () => unknown, label: string, seen?: string) => {
    const state = p.hass.states[id];
    const silent = seen !== undefined && isSilent(seen);
    return html`<div class="row" style="flex-wrap:wrap"><div class="grow" style="min-width:150px">${entityName(state, id)}<div class="small muted">${id}</div>
        ${silent ? html`<div class="small bad">Zuletzt gemeldet am ${date(seen.slice(0, 10))}</div>` : nothing}</div>
      <span class="num ${state ? "" : "bad"}">${entityValue(state)}</span>
      <button class="btn quiet sm" aria-label="${entityName(state, id)} ${label}" @click=${remove}>${label}</button></div>`;
  };
  const pickPrice = () => p.choose({
    title: "Strompreis", hint: "Preis pro Kilowattstunde, zum Beispiel in €/kWh oder ct/kWh.", accept: isPrice, first: likelyPrice, taken: [e.price],
    submit: (id) => save({ price: id }),
  });
  const add = (label: string, click: () => unknown) => html`<button class="btn quiet sm" style="align-self:flex-start" @click=${click}>${icon("plus")}${label}</button>`;
  const setting = (title: string, hint: string, missing: boolean, content: unknown) => html`<div class="setting">
    <div><div class="row"><h2>${title}</h2>${missing ? html`<span class="tag todo">Fehlt noch</span>` : nothing}</div><p class="small muted" style="margin-top:4px">${hint}</p></div>
    <div>${content}</div></div>`;
  const price = setting("Strompreis", "Gilt für jeden Verbrauch ab dem Moment, in dem sich der Preis ändert.", !e.price,
    e.price ? entity(e.price, pickPrice, "Ändern") : add("Entität wählen", pickPrice));
  const meter = ({ source, title, hint, needed }: (typeof inputs)[number]) => setting(title, hint, needed && !e[source].length, html`
    ${e[source].map((id) => entity(id, () => p.ask({
      title: `${entityName(p.hass.states[id], id)} entfernen?`,
      text: "Der bisherige Verbrauch bleibt in der Abrechnung. Neuer Verbrauch wird nicht mehr gezählt.",
      fields: [], confirm: "Entfernen", submit: () => save({ [source]: e[source].filter((x) => x !== id) }),
    }), "Entfernen", s.seen.find((x) => x.source === source && x.entity === id)?.seen))}
    ${add(e[source].length ? "Weiterer Zähler" : "Entität wählen", () => p.choose({
      title, hint: "Stromzähler, der immer weiter zählt. Gezählt wird ab jetzt. Mehrere Zähler werden addiert.", accept: isMeter,
      taken: inputs.flatMap((i) => e[i.source]),
      submit: (id) => save({ [source]: [...e[source], id] }),
    }))}`);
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
    <section class="card"><div class="list">${price}${inputs.map(meter)}</div></section>`;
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
        <button class="btn quiet sm" @click=${() => p.ask({
          title: "Tatsächlich gezahlt",
          text: "Nur nötig, wenn die Mieter mehr oder weniger als vereinbart gezahlt haben. Leer gilt die vereinbarte Summe.",
          fields: [{ name: "paid", label: "Summe der Vorauszahlungen", type: "money", value: amount(period.paid_override), optional: true }],
          submit: (v) => p.act("PUT", "/period", { end_on: period.end_on, water_invoice: period.water_invoice ?? null, paid_override: v.paid || null }),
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
          <button class="btn lg" ?disabled=${p.busy || !period.ended} @click=${() => p.run(async () => {
            const v = values();
            p.ask({
              title: "Abrechnung jetzt erstellen?",
              text: `${balance(figures, false)}: ${euro(Math.abs(Number(figures.balance)))}. Neue Vorauszahlung ab ${month(v.from)}: ${euro(v.down_payment)}. Das lässt sich nicht rückgängig machen.`,
              fields: [], confirm: "Abrechnung erstellen",
              submit: async () => { await p.act("POST", "/bill", v); p.go("archive"); },
            });
          })}>Abrechnung erstellen</button></section>
      </div>
    </div>`;
}
