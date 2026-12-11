// Building blocks shared by both panels.

import { html, nothing, svg, type TemplateResult } from "lit";
import { euro, number, monthLetter, month, type Bill, type Change, type Difference, type Figures, type State } from "./lib";

const paths = {
  camera: svg`<path d="M4 8h3l2-3h6l2 3h3v11H4z"/><circle cx="12" cy="13" r="3.5"/>`,
  check: svg`<path d="M5 13l4 4L19 7"/>`,
  back: svg`<path d="M15 5l-7 7 7 7"/>`,
  next: svg`<path d="M9 5l7 7-7 7"/>`,
  plus: svg`<path d="M12 5v14M5 12h14"/>`,
  download: svg`<path d="M12 4v11m-5-5l5 5 5-5M5 20h14"/>`,
  turn: svg`<path d="M19 12a7 7 0 1 1-2.5-5.4M17 2v5h-5"/>`,
  menu: svg`<path d="M4 6h16M4 12h16M4 18h16"/>`,
};
export const icon = (name: keyof typeof paths) => html`<svg class="ic" viewBox="0 0 24 24" aria-hidden="true">${paths[name]}</svg>`;

export const row = (name: unknown, value: unknown, hint: unknown = nothing) => html`
  <div class="row"><div class="grow">${name}${hint === nothing ? nothing : html`<div class="small muted">${hint}</div>`}</div><span class="num">${value}</span></div>`;

const signed = (c: Change): string => {
  if (c.status === "new") return "neu";
  if (c.status === "dropped") return "entfallen";
  const value = c.percent ?? c.difference;
  if (value === null) return "";
  const text = c.percent === null ? euro(Math.abs(Number(value))) : `${number(Math.abs(Number(value)), 1)} %`;
  return `${Number(value) > 0 ? "▲" : Number(value) < 0 ? "▼" : "="} ${text}`;
};

export function balance(f: { balance: string }, own: boolean): string {
  const value = Number(f.balance);
  if (value === 0) return "Ausgeglichen";
  if (own) return value > 0 ? "Ihre Nachzahlung" : "Ihr Guthaben";
  return value > 0 ? "Nachzahlung der Mieter" : "Guthaben der Mieter";
}

/** Compares what the tenants pay with what they will probably need. */
export function verdict(s: State, gauge: boolean): TemplateResult {
  const e = s.estimate;
  if (!e) return html`<p class="small muted">Ob der Betrag passt, zeigt sich nach der ersten Abrechnung.</p>`;
  const current = Number(s.down_payment.current);
  const need = Number(e.monthly);
  const top = Math.max(current, need, 1) * 1.15;
  const text = `Voraussichtlich nötig: ${euro(need)} im Monat`;
  return html`${gauge ? html`<div class="gauge" role="img" aria-label="Vorauszahlung ${euro(current)}, ${text}"><span style="width:${(current / top) * 100}%"></span><i style="left:${(need / top) * 100}%"></i></div>` : nothing}
    <p class="small muted">${text}</p>`;
}
export const verdictTag = (s: State) => {
  const e = s.estimate;
  if (!e) return nothing;
  const [css, label] = { too_low: ["low", "▼ Zu niedrig"], fits: ["ok", "Passt"], too_high: ["todo", "▲ Zu hoch"] }[e.verdict];
  return html`<span class="tag ${css}">${label}</span>`;
};

export function comparison(bill: Bill, previous: string): TemplateResult {
  const c = bill.comparison!;
  const top = Math.max(1, ...c.costs.flatMap((x) => [Number(x.previous ?? 0), Number(x.current ?? 0)]));
  const bar = (value: string | null, color: string) =>
    value === null ? nothing : html`<span class=${color} style="width:${(Number(value) / top) * 100}%"></span>`;
  return html`<section class="card">
    <h2>Vergleich mit dem vorigen Zeitraum</h2>
    <div class="row small muted" style="gap:8px;flex-wrap:wrap"><span class="dot prev"></span>${previous}<span class="dot warm" style="margin-left:8px"></span>${bill.label}</div>
    <div class="list">
      ${[...c.costs].sort((a, b) => Number(b.current ?? 0) - Number(a.current ?? 0)).map((x) => html`<div>
        <div class="row"><span class="grow">${x.name}</span><span class="num">${x.current === null ? "–" : euro(x.current)}</span><span class="tag">${signed(x)}</span></div>
        <div class="pair" aria-hidden="true">${bar(x.previous, "prev")}${bar(x.current, "warm")}</div>
      </div>`)}
    </div>
    ${c.per_day ? html`<p class="small muted">Die Zeiträume sind verschieden lang. Prozentwerte vergleichen Werte pro Tag.</p>` : nothing}
  </section>`;
}

/** Fits above a narrow bar. */
const short = (value: number) => (value >= 1000 ? `${number(value / 1000, 1)}k` : number(value));

export function heatingChart(monthly: Record<string, string>): TemplateResult | typeof nothing {
  const entries = Object.entries(monthly).sort(([a], [b]) => a.localeCompare(b));
  const top = Math.max(...entries.map(([, v]) => Number(v)));
  if (entries.length < 2 || top <= 0) return nothing;
  const [best, value] = entries.find(([, v]) => Number(v) === top)!;
  const summary = `Höchster Monat: ${month(best)} mit ${number(value)} kWh`;
  return html`<section class="card">
    <h2>Heizung pro Monat <span class="muted">in kWh</span></h2>
    <div class="cols" role="img" aria-label=${summary}>
      ${entries.map(([m, v]) => html`<span title="${month(m)}: ${number(v)} kWh"><small>${short(Number(v))}</small><i style="height:calc((100% - 18px) * ${Number(v) / top})"></i></span>`)}
    </div>
    <div class="colnames" aria-hidden="true">${entries.map(([m]) => html`<span>${monthLetter(m)}</span>`)}</div>
    <p class="small muted">${summary}</p>
  </section>`;
}

/** More years than this go into a list instead of tabs. */
const MANY = 5;

export function bills(list: Bill[], own: boolean, selected: number | null, select: (id: number) => void, open: (bill: Bill) => void, openLandlord?: (bill: Bill) => void): TemplateResult {
  if (!list.length) {
    return html`<section class="card center"><h2>Noch keine Abrechnung</h2><p class="muted">Hier erscheinen alle Abrechnungen, sobald die erste fertig ist.</p></section>`;
  }
  const index = Math.max(0, list.findIndex((b) => b.id === selected));
  const bill = list[index];
  return html`
    ${list.length > MANY ? html`<div class="row">
      <button class="btn quiet sm" aria-label="Älterer Zeitraum" ?disabled=${index === list.length - 1} @click=${() => select(list[index + 1].id)}>${icon("back")}</button>
      <label class="field grow"><select aria-label="Zeitraum" @change=${(e: Event) => select(Number((e.target as HTMLSelectElement).value))}>
        ${list.map((b) => html`<option value=${b.id} .selected=${b === bill}>${b.label}</option>`)}</select></label>
      <button class="btn quiet sm" aria-label="Neuerer Zeitraum" ?disabled=${index === 0} @click=${() => select(list[index - 1].id)}>${icon("next")}</button>
    </div>` : list.length > 1 ? html`<div class="tabs" role="group" aria-label="Zeitraum">${list.map((b) => html`<button aria-pressed=${b === bill} @click=${() => select(b.id)}>${b.label}</button>`)}</div>` : nothing}
    <section class="card">
      <div class="head">
        <div><p class="muted" style="margin-bottom:8px">${bill.label} · ${balance(bill.figures, own)}</p>
          <span class="big">${euro(Math.abs(Number(bill.figures.balance)))}</span></div>
        <div class="list grow" style="max-width:400px;min-width:240px">
          ${row(html`<span class="muted">Kosten</span>`, euro(bill.figures.total))}
          ${row(html`<span class="muted">Vorauszahlungen</span>`, euro(bill.figures.paid))}
        </div>
      </div>
      <div class="row" style="flex-wrap:wrap"><button class="btn" @click=${() => open(bill)}>${icon("download")}PDF öffnen</button>
        ${!own && openLandlord ? html`<button class="btn quiet" @click=${() => openLandlord(bill)}>${icon("download")}Eigene Übersicht</button>` : nothing}</div>
    </section>
    ${bill.comparison
      ? comparison(bill, list[index + 1].label)
      : html`<section class="card"><h2>Kosten</h2><div class="list">${bill.figures.lines.map((l) => row(l.name, euro(l.share)))}</div></section>`}
    ${differences(bill.figures, own, true)}`;
}

/** Total meters that counted more than their sub-meters, as far as the tenants carry it. The bill shows the same. */
export function differences(f: Figures, own = false, card = false) {
  const shown = (f.differences ?? []).filter((d) => Number(d.tenant) > 0 || d.scaled);
  if (!shown.length) return nothing;
  const amount = (d: Difference, v: string) => `${number(v, d.unit === "m³" ? 3 : 0)} ${d.unit}`;
  const who = own ? "Sie tragen" : "Mieter tragen";
  const list = html`<div class="list small">${shown.map((d) => row(d.name, euro(d.tenant_cost),
    d.scaled ? "Einzelzähler auf den Gesamtzähler gekürzt" : `${amount(d, d.difference)} mehr als die Einzelzähler, ${who} ${amount(d, d.tenant)}`))}</div>`;
  return card
    ? html`<section class="card"><h2>Differenzen zwischen Gesamt- und Einzelzählern</h2>${list}</section>`
    : html`<h3 style="margin-top:8px">Davon aus Differenzen</h3>${list}`;
}
