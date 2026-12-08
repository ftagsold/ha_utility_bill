// Building blocks shared by both panels.

import { html, nothing, svg, type TemplateResult } from "lit";
import { euro, number, monthLetter, month, type Bill, type Change } from "./lib";

const paths = {
  camera: svg`<path d="M4 8h3l2-3h6l2 3h3v11H4z"/><circle cx="12" cy="13" r="3.5"/>`,
  check: svg`<path d="M5 13l4 4L19 7"/>`,
  back: svg`<path d="M15 5l-7 7 7 7"/>`,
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

export function bills(list: Bill[], own: boolean, open: (bill: Bill) => void): TemplateResult {
  if (!list.length) {
    return html`<section class="card center"><h2>Noch keine Abrechnung</h2><p class="muted">Hier erscheinen alle Abrechnungen, sobald die erste fertig ist.</p></section>`;
  }
  const [latest, ...older] = list;
  return html`
    <section class="card">
      <div class="head">
        <div><p class="muted" style="margin-bottom:8px">${latest.label} · ${balance(latest.figures, own)}</p>
          <span class="big">${euro(Math.abs(Number(latest.figures.balance)))}</span></div>
        <div class="list grow" style="max-width:400px;min-width:240px">
          ${row(html`<span class="muted">Kosten</span>`, euro(latest.figures.total))}
          ${row(html`<span class="muted">Vorauszahlungen</span>`, euro(latest.figures.paid))}
        </div>
      </div>
      <button class="btn" @click=${() => open(latest)}>${icon("download")}PDF öffnen</button>
    </section>
    ${latest.comparison
      ? comparison(latest, older[0].label)
      : html`<section class="card"><h2>Kosten</h2><div class="list">${latest.figures.lines.map((l) => row(l.name, euro(l.share)))}</div></section>`}
    ${older.length
      ? html`<section class="card"><h2>Frühere Abrechnungen</h2><div class="list">${older.map((b) => html`<div class="row">
          <div class="grow">${b.label}<div class="small muted">Kosten ${euro(b.figures.total)}, ${balance(b.figures, own)} ${euro(Math.abs(Number(b.figures.balance)))}</div></div>
          <button class="btn quiet sm" @click=${() => open(b)}>PDF</button></div>`)}</div></section>`
      : nothing}`;
}
