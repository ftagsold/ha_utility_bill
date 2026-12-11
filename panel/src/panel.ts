// Panel inside Home Assistant. Which side is shown depends on the instance it runs in.

import { LitElement, html, nothing, css } from "lit";
import { Api, date, dayMonth, endOf, entityName, entityValue, euro, interval, kwh, month, number, parse, plain, startOf, todo, usage, type Fixed, type Hass, type HassEntity, type Meter, type State } from "./lib";
import * as landlord from "./landlord";
import "./reading";
import type { ReadingView } from "./reading";
import { style } from "./style";
import { bills, heatingChart, icon, row, verdict, verdictTag } from "./ui";

export interface Field {
  name: string;
  label: string;
  type?: "text" | "lines" | "money" | "number" | "meter" | "date" | "select";
  value?: string;
  options?: [string, string][];
  optional?: boolean;
  /** Free text, but these come up while typing. */
  suggest?: string[];
}
interface Dialog {
  title: string;
  text?: string;
  fields: Field[];
  confirm?: string;
  remove?: () => Promise<unknown>;
  /** Rebuilds the fields when a select changes, so the form can depend on what was picked. */
  rebuild?: (values: Record<string, string>) => Field[];
  submit: (values: Record<string, string>) => Promise<unknown>;
}
interface Picker {
  title: string;
  hint: string;
  accept: (e: HassEntity) => boolean;
  first?: (e: HassEntity) => boolean;
  taken: string[];
  submit: (id: string) => Promise<unknown>;
  /** What is chosen now, read fresh on every render. Shown on top. */
  chosen?: () => string[];
  /** Takes one of the chosen out again, never the last one. */
  remove?: (id: string) => Promise<unknown>;
  /** Picking adds and keeps the dialog open; otherwise picking closes it. */
  multiple?: boolean;
}
type Tab = "settings" | "overview" | "readings" | "rooms" | "costs" | "bill" | "archive" | "now";

/** Footer for the water line: split by consumption, so a share instead of units. */
function waterNote(f: Fixed) {
  const pct = Math.round(Number(f.share ?? 0) * 100);
  const house = html`Haus ${euro(f.rate.amount)} ${interval(f.rate.every)}`;
  return f.estimated
    ? html`${house}, nach Verbrauch · Ihr Anteil ${pct} % (geschätzt, endgültig nach der ersten Abrechnung)`
    : html`${house}, nach Verbrauch letztes Jahr · Ihr Anteil ${pct} %`;
}

const tabs: Record<string, [Tab, string][]> = {
  tenant: [["now", "Aktuell"], ["readings", "Ablesung"], ["archive", "Abrechnungen"]],
  landlord: [["overview", "Übersicht"], ["readings", "Ablesung"], ["rooms", "Räume"], ["costs", "Kosten"], ["bill", "Abrechnung"], ["archive", "Archiv"], ["settings", "Einstellungen"]],
};

export class Panel extends LitElement {
  static properties = {
    hass: { attribute: false }, narrow: { type: Boolean }, panel: { attribute: false },
    state: { state: true }, failed: { state: true }, tab: { state: true }, reading: { state: true }, room: { state: true }, bill: { state: true },
    dialog: { state: true }, picker: { state: true }, search: { state: true }, typed: { state: true }, dialogError: { state: true }, busy: { state: true },
    reset: { state: true },
  };
  declare reset: { running: boolean; phase: string; done: number; total: number; done_at_least_once: boolean; error: string | null } | null;
  declare hass: Hass;
  declare narrow: boolean;
  declare panel: { config?: { theme?: string } } | undefined;
  declare state: State | null;
  declare failed: string;
  declare tab: Tab | null;
  declare reading: { meter: number; kind: "start" | "end" } | null;
  declare room: number | null;
  /** Bill on screen in the archive, the newest if null. */
  declare bill: number | null;
  declare dialog: Dialog | null;
  declare picker: Picker | null;
  declare search: string;
  /** What is typed into fields with suggestions, to narrow them down. */
  declare typed: Record<string, string>;
  declare dialogError: string;
  declare busy: boolean;

  api = new Api(undefined as unknown as Hass);
  private timer = 0;
  private request = 0;
  private themed = "";

  constructor() {
    super();
    this.state = this.tab = this.reading = this.dialog = this.picker = null;
    this.room = this.bill = this.reset = null;
    this.failed = this.dialogError = this.search = "";
    this.typed = {};
    this.busy = false;
  }

  /** Danger zone: confirm with the tenant name, start the reset, then watch its progress. */
  async startReset(confirm: string) {
    await this.api.send("POST", "/danger/reset", { confirm });
    this.reset = { running: true, phase: "Vorbereiten", done: 0, total: 0, done_at_least_once: false, error: null };
    void this.pollReset();
  }

  private async pollReset() {
    try {
      this.reset = await this.api.json("GET", "/danger/progress");
    } catch {
      // keep the last state, try again
    }
    if (this.reset?.running) {
      window.setTimeout(() => this.pollReset(), 1000);
    } else if (this.reset?.done_at_least_once) {
      // the old tab may need data an empty system no longer has, start over at the front
      history.replaceState(null, "", location.pathname + location.search);
      location.reload();
    }
  }

  connectedCallback() {
    super.connectedCallback();
    this.timer = window.setInterval(() => this.refresh(), 30_000);
    document.addEventListener("visibilitychange", this.refresh);
    window.addEventListener("popstate", this.onPop);
    if (this.hass) void this.load();
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    clearInterval(this.timer);
    document.removeEventListener("visibilitychange", this.refresh);
    window.removeEventListener("popstate", this.onPop);
  }

  /** Home Assistant sets hass on every state change of the house, most of them do not matter here. */
  shouldUpdate(changed: Map<string, unknown>) {
    if (!changed.has("hass") || changed.size > 1) return true;
    const old = changed.get("hass") as Hass | undefined;
    return !old || old.themes !== this.hass.themes;
  }

  willUpdate(changed: Map<string, unknown>) {
    if (!changed.has("hass")) return;
    const first = !this.api.hass;
    this.api.hass = this.hass;
    this.theme();
    if (first) void this.load();
  }

  /** A theme that dashboards choose per view, the panel has to apply it on its own. */
  private theme() {
    const { themes, darkMode } = this.hass.themes ?? {};
    const name = this.panel?.config?.theme;
    const theme = name ? themes?.[name] : undefined;
    const key = `${name}${!!theme}${darkMode}`;
    if (key !== this.themed) {
      this.themed = key;
      if (theme) {
        const { modes, ...base } = theme;
        for (const [k, v] of Object.entries({ ...base, ...modes?.[darkMode ? "dark" : "light"] })) this.style.setProperty(`--${k}`, String(v));
      }
      this.style.setProperty("--ub-scheme", darkMode ? "dark" : "light");
    }
  }

  /** Dark text on light accent colors. */
  updated() {
    const probe = this.renderRoot.querySelector<HTMLElement>(".probe");
    if (!probe) return;
    const rgb = getComputedStyle(probe).color.match(/[\d.]+/g)?.slice(0, 3).map(Number);
    if (!rgb) return;
    const [r, g, b] = rgb.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
    this.style.setProperty("--ub-on-accent", 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.35 ? "#161412" : "#fff");
    const dialog = this.renderRoot.querySelector("dialog");
    if (dialog && !dialog.open) dialog.showModal();
  }

  // ---- data ----

  private refresh = () => {
    // forms keep what was typed, so only plain views reload on their own
    const typing = this.dialog || this.picker || this.busy || this.reading || this.tab === "costs" || this.tab === "bill";
    if (document.visibilityState === "visible" && this.hass && !typing) void this.load();
  };

  async load() {
    const request = ++this.request;
    try {
      const state = await this.api.json<State>("GET", "/state");
      if (request !== this.request) return;
      this.state = state;
      this.failed = "";
      if (this.tab === null) {
        // first load: take the tab from the URL so a shared link or a reload lands right
        this.tab = this.tabFrom(location.hash, state.role);
        this.pushView(true);
      }
    } catch (e) {
      if (request === this.request) this.failed = (e as Error).message;
    }
  }

  /** Changes something and shows the result. Errors reach the caller. */
  async act<T>(method: string, path: string, body?: unknown): Promise<T> {
    const result = await this.api.json<T>(method, path, body);
    await this.load();
    return result;
  }

  /** For buttons: one at a time, errors as a notification. */
  async run(action: () => Promise<unknown>) {
    if (this.busy) return;
    this.busy = true;
    try {
      await action();
    } catch (e) {
      this.notify((e as Error).message ?? "Das hat nicht geklappt.");
    } finally {
      this.busy = false;
    }
  }

  private notify(message: string) {
    this.dispatchEvent(new CustomEvent("hass-notification", { detail: { message }, bubbles: true, composed: true }));
  }

  // ---- navigation ----

  go(tab: Tab) {
    if (!this.leaveReading()) return;
    this.reading = null;
    this.room = this.bill = null;
    this.tab = tab;
    this.pushView();
    window.scrollTo(0, 0);
    void this.load();
  }

  read(meter: Meter) {
    const kind = todo(meter, this.state!.period!.open) ?? (endOf(meter) ? "end" : "start");
    this.reading = { meter: meter.id, kind };
    this.tab = "readings";
    this.pushView();
    window.scrollTo(0, 0);
  }

  // ---- url / history ----

  /** The tab from a URL hash, or the role's first tab if the hash names none. */
  private tabFrom(hash: string, role: string): Tab {
    const id = hash.replace(/^#/, "") as Tab;
    return tabs[role]?.some(([t]) => t === id) ? id : tabs[role][0][0];
  }

  /** Writes the current view into the URL so the browser and Android back buttons work. */
  private pushView(replace = false) {
    const view = { tab: this.tab, reading: this.reading };
    const url = `#${this.tab ?? ""}`;
    if (replace) history.replaceState(view, "", url);
    else history.pushState(view, "", url);
  }

  /** True if it is fine to leave an open reading, after asking about an unsaved photo. */
  private leaveReading() {
    const view = this.renderRoot.querySelector<ReadingView>("ub-reading");
    return !view?.unsaved || confirm("Das Foto ist noch nicht gespeichert. Trotzdem verlassen?");
  }

  private onPop = (event: PopStateEvent) => {
    const view = event.state as { tab?: Tab; reading?: { meter: number; kind: "start" | "end" } | null } | null;
    const staysInReading = !!view?.reading;
    if (!staysInReading && !this.leaveReading()) {
      // cancelled: redo the entry we just stepped away from
      this.pushView();
      return;
    }
    const role = this.state?.role ?? "landlord";
    this.tab = view?.tab ?? this.tabFrom(location.hash, role);
    this.reading = view?.reading ?? null;
    this.room = this.bill = null;
    window.scrollTo(0, 0);
    void this.load();
  };

  async editRoom(id: number) {
    this.room = id;
    await this.updateComplete;
    this.renderRoot.querySelector("#room")?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  }

  ask(dialog: Dialog) {
    this.dialogError = "";
    this.typed = Object.fromEntries(dialog.fields.filter((f) => f.suggest).map((f) => [f.name, f.value ?? ""]));
    this.dialog = dialog;
  }

  choose(picker: Picker) {
    this.dialogError = this.search = "";
    this.picker = picker;
  }

  // ---- dialog ----

  private renderPicker(p: Picker) {
    const chosen = p.chosen?.() ?? [];
    const words = this.search.toLowerCase().split(/\s+/).filter(Boolean);
    const found = Object.values(this.hass.states)
      .filter((e) => p.accept(e) && !p.taken.includes(e.entity_id) && !chosen.includes(e.entity_id))
      .map((e) => ({ e, name: entityName(e, e.entity_id), first: p.first?.(e) ? 0 : 1 }))
      .filter(({ e, name }) => words.every((w) => `${name} ${e.entity_id}`.toLowerCase().includes(w)))
      .sort((a, b) => a.first - b.first || a.name.localeCompare(b.name, "de"));
    const close = () => { if (!this.busy) this.picker = null; };
    const pick = async (id: string) => {
      if (this.busy) return;
      this.busy = true;
      this.dialogError = "";
      try {
        await p.submit(id);
        if (!p.multiple) this.picker = null;
      } catch (e) {
        this.dialogError = (e as Error).message;
      } finally {
        this.busy = false;
      }
    };
    return html`<dialog aria-labelledby="title" @cancel=${(e: Event) => { e.preventDefault(); close(); }}>
      <form novalidate @submit=${(e: Event) => e.preventDefault()}>
        <h2 id="title" style="font-size:20px">${p.title}</h2>
        <p class="muted small">${p.hint}</p>
        ${chosen.length ? html`<div class="list">${chosen.map((id) => html`<div class="row"><div class="grow">${entityName(this.hass.states[id], id)}<div class="small muted">${id}</div></div>
          <span class="num">${entityValue(this.hass.states[id])}</span>
          ${p.remove ? html`<button type="button" class="btn quiet sm" ?disabled=${this.busy} @click=${() => this.run(() => p.remove!(id))}>Entfernen</button>` : nothing}</div>`)}</div>` : nothing}
        <label class="field">Suchen<input type="search" autocomplete="off" autofocus .value=${this.search} @input=${(e: Event) => (this.search = (e.target as HTMLInputElement).value)}></label>
        ${this.dialogError ? html`<p class="bad" role="alert">${this.dialogError}</p>` : nothing}
        <div class="list" style="max-height:45vh;overflow-y:auto">
          ${found.slice(0, 100).map(({ e, name }) => html`<button type="button" class="plain row" ?disabled=${this.busy} @click=${() => pick(e.entity_id)}>
            <div class="grow">${name}<div class="small muted">${e.entity_id}</div></div><span class="num">${entityValue(e)}</span></button>`)}
          ${found.length ? nothing : html`<p class="muted">Nichts Passendes gefunden.</p>`}
          ${found.length > 100 ? html`<p class="small muted">Es gibt noch mehr, bitte genauer suchen.</p>` : nothing}
        </div>
        <div class="row end"><button type="button" class="btn ${p.multiple ? "" : "quiet"}" @click=${close}>${p.multiple ? "Fertig" : "Abbrechen"}</button></div>
      </form></dialog>`;
  }

  private async submit(event: SubmitEvent) {
    event.preventDefault();
    const dialog = this.dialog!;
    const data = new FormData(event.target as HTMLFormElement);
    const values: Record<string, string> = {};
    for (const f of dialog.fields) {
      let value = String(data.get(f.name) ?? "").trim();
      if (value && (f.type === "money" || f.type === "number" || f.type === "meter")) {
        const parsed = parse(value, f.type === "meter");
        if (parsed === null || (f.type !== "number" && Number(parsed) < 0)) {
          this.dialogError = `${f.label}: Bitte eine Zahl eintragen.`;
          return;
        }
        value = parsed;
      }
      if (!value && !f.optional) {
        this.dialogError = `Bitte ausfüllen: ${f.label}`;
        return;
      }
      values[f.name] = value;
    }
    await this.finish(dialog, () => dialog.submit(values));
  }

  private async finish(dialog: Dialog, action: () => Promise<unknown>) {
    if (this.busy) return;
    this.busy = true;
    this.dialogError = "";
    try {
      await action();
      if (this.dialog === dialog) this.dialog = null;
    } catch (e) {
      this.dialogError = (e as Error).message;
    } finally {
      this.busy = false;
    }
  }

  /** A select changed: rebuild the dialog's fields from the current input values. */
  private rebuildDialog = () => {
    const d = this.dialog;
    if (!d?.rebuild) return;
    const form = this.renderRoot.querySelector<HTMLFormElement>("dialog form");
    const values: Record<string, string> = {};
    if (form) for (const [k, v] of new FormData(form)) values[k] = String(v);
    this.dialog = { ...d, fields: d.rebuild(values) };
  };

  /** Suggestions under a free text field: narrowed down while typing, a tap fills the field. */
  private chips(f: Field) {
    const typed = (this.typed[f.name] ?? "").trim().toLowerCase();
    const exact = f.suggest!.some((x) => x.toLowerCase() === typed);
    // after picking one, show all again so changing the mind is one tap
    const shown = f.suggest!.filter((x) => exact || !typed || x.toLowerCase().includes(typed)).slice(0, 8);
    const fill = (value: string) => {
      const input = this.renderRoot.querySelector<HTMLInputElement>(`dialog [name="${f.name}"]`);
      if (input) input.value = value;
      this.typed = { ...this.typed, [f.name]: value };
    };
    if (!shown.length) return nothing;
    return html`<div class="chips">${shown.map((x) => html`<button type="button" class="chip" aria-pressed=${x.toLowerCase() === typed} @click=${() => fill(x)}>${x}</button>`)}</div>`;
  }

  private renderDialog(d: Dialog) {
    const control = (f: Field) => {
      if (f.type === "lines") return html`<textarea name=${f.name} rows="3" .value=${f.value ?? ""}></textarea>`;
      if (f.type === "select") return html`<select name=${f.name} @change=${this.rebuildDialog}>${f.options!.map(([v, l]) => html`<option value=${v} ?selected=${v === f.value}>${l}</option>`)}</select>`;
      const numeric = f.type === "money" || f.type === "number" || f.type === "meter";
      if (f.suggest) return html`<input name=${f.name} autocomplete="off" .value=${f.value ?? ""}
        @input=${(e: Event) => (this.typed = { ...this.typed, [f.name]: (e.target as HTMLInputElement).value })}>`;
      return html`<input name=${f.name} type=${f.type === "date" ? "date" : "text"} inputmode=${numeric ? "decimal" : "text"} autocomplete="off" .value=${f.value ?? ""}>`;
    };
    return html`<dialog aria-labelledby="title" @cancel=${(e: Event) => { e.preventDefault(); if (!this.busy) this.dialog = null; }}>
      <form novalidate @submit=${this.submit}>
        <h2 id="title" style="font-size:20px">${d.title}</h2>
        ${d.text ? html`<p class="muted">${d.text}</p>` : nothing}
        ${d.fields.map((f) => html`<div class="stack" style="gap:0"><label class="field">${f.label}${control(f)}</label>${f.suggest ? this.chips(f) : nothing}</div>`)}
        ${this.dialogError ? html`<p class="bad" role="alert">${this.dialogError}</p>` : nothing}
        <div class="row end">
          ${d.remove ? html`<button type="button" class="btn quiet" ?disabled=${this.busy} @click=${() => this.finish(d, d.remove!)}>Entfernen</button><span class="grow"></span>` : nothing}
          <button type="button" class="btn quiet" ?disabled=${this.busy} @click=${() => (this.dialog = null)}>Abbrechen</button>
          <button class="btn" ?disabled=${this.busy}>${this.busy ? "Moment …" : (d.confirm ?? "Speichern")}</button>
        </div>
      </form></dialog>`;
  }

  // ---- readings ----

  private renderReadings() {
    const s = this.state!;
    const period = s.period!;
    const own = s.meters.filter((m) => m.party === s.role);
    const need = own.filter((m) => todo(m, period.open));
    if (this.reading) {
      const { meter: id, kind } = this.reading;
      const meter = s.meters.find((m) => m.id === id);
      if (meter) {
        return html`${[html`<ub-reading .meter=${meter} .kind=${kind} .api=${this.api}
          .open=${kind === "start" ? true : period.open} .progress=${need.length ? `noch ${need.length}` : ""}
          @back=${() => history.back()} @saved=${() => this.saved(meter)}></ub-reading>`]}`;
      }
    }
    const done = own.length - need.length;
    const starts = need.some((m) => !startOf(m));
    const header = !own.length
      ? html`<section class="card center"><h2>Noch keine Zähler</h2><p class="muted">${s.role === "tenant" ? "Ihr Vermieter hat noch keine Räume eingerichtet." : "Bitte zuerst Räume und Zähler anlegen."}</p></section>`
      : need.length
      ? html`<section class="card">
          <div class="row"><h2 class="grow">Noch ${need.length} Zähler</h2><span class="num">${done} von ${own.length}</span></div>
          <div class="bar"><span style="width:${(done / own.length) * 100}%"></span></div>
          <p class="small muted">${starts ? "Bitte den aktuellen Stand als Anfangsstand eintragen." : `Bitte zum ${dayMonth(period.end_on)} ablesen. Danach folgt die Abrechnung.`}</p></section>`
      : period.open
      ? html`<section class="card center"><span class="check">${icon("check")}</span><h2 style="font-size:20px">Alles abgelesen</h2><p class="muted">${s.role === "tenant" ? "Vielen Dank! Bis zur Abrechnung können Sie Werte noch ändern." : "Bis zur Abrechnung lassen sich Werte noch ändern."}</p></section>`
      : html`<section class="card center"><h2 style="font-size:20px">Gerade nichts zu tun</h2><p class="muted">Die nächste Ablesung beginnt am ${date(period.opens_on)}.</p></section>`;
    if (s.role !== "landlord") return html`${header}${this.renderRooms(own)}`;
    // landlord order: remaining, tenant meters, own meters, electricity
    const tenant = s.meters.filter((m) => m.party === "tenant");
    const mine = s.meters.filter((m) => m.party === "landlord");
    const group = (title: string, list: Meter[]) => (list.length ? html`<h1 style="font-size:20px">${title}</h1>${this.renderRooms(list)}` : nothing);
    return html`${header}
      ${group("Zähler der Mieter", tenant)}
      ${group("Eigene Zähler", mine)}
      ${landlord.energyReadings(this)}`;
  }

  private renderRooms(meters: Meter[]) {
    const open = this.state!.period!.open;
    const groups = Map.groupBy(meters, (m) => m.room_id ?? 0);
    return html`<div class="grid2">${[...groups.values()].map((list) => html`<section class="card"><h2>${list[0].room || "Hauptwasserzähler"}</h2><div class="list">
      ${list.map((m) => {
        const need = todo(m, open);
        const end = endOf(m);
        const start = startOf(m);
        const label = m.main ? (m.name || "Hauptwasserzähler") : m.label;
        const hint = end ? `${number(usage(m, Number(end.value)), m.decimals)} m³ verbraucht` : start ? `Anfang ${number(start.value, m.decimals)}` : "Anfangsstand fehlt";
        const text = html`<span class="dot ${m.water}"></span><div class="grow">${label}<div class="small muted">${hint}</div></div>`;
        return need
          ? html`<div class="row">${text}<button class="btn sm" aria-label="Foto: ${m.room}, ${m.label}" @click=${() => this.read(m)}>${icon("camera")}Foto</button></div>`
          : html`<button class="plain row" @click=${() => this.read(m)}>${text}<span class="num">${end ? number(end.value, m.decimals) : ""}</span>${end ? html`<span class="tag ok">Fertig</span>` : nothing}</button>`;
      })}</div></section>`)}</div>`;
  }

  /** Straight on to the next meter. */
  private async saved(meter: Meter) {
    this.reading = null;
    await this.load();
    const s = this.state!;
    const need = s.meters.filter((m) => m.party === meter.party && todo(m, s.period!.open));
    // all start readings first, otherwise the same meter would come twice in a row
    const next = need.find((m) => !startOf(m)) ?? need[0];
    await this.updateComplete;
    if (next && meter.party === s.role) this.read(next);
    else {
      // the reading is closed now, drop it from the current history entry
      this.pushView(true);
      window.scrollTo(0, 0);
    }
  }

  // ---- tenant ----

  private renderNow() {
    const s = this.state!;
    const e = s.energy;
    const next = s.down_payment.next;
    const share = e.hot_water.share;
    const need = s.meters.filter((m) => todo(m, s.period!.open));
    return html`${need.length ? html`<section class="card"><div class="head">
        <div class="grow"><h2>Noch ${need.length} Zähler abzulesen</h2><p class="small muted">Bitte zum ${dayMonth(s.period!.end_on)}.</p></div>
        <button class="btn" @click=${() => this.go("readings")}>Jetzt ablesen</button></div></section>` : nothing}
      <div class="grid2">
      <section class="card">
        <div class="row"><span class="muted grow">Ihre monatliche Vorauszahlung</span>${verdictTag(s)}</div>
        <span class="big">${euro(s.down_payment.current)}</span>
        <div>${verdict(s, true)}</div>
        <p class="small muted">${next ? html`Ab ${month(next.from)}: <span class="num">${euro(next.amount)}</span>` : "Nach der nächsten Abrechnung kann sich der Betrag ändern."}</p>
      </section>
      <section class="card">
        <h2>Dieser Zeitraum</h2>
        <p class="small muted">${date(s.period!.start_on)} bis ${date(s.period!.end_on)}</p>
        <div class="list">${row("Stromkosten bisher", euro(e.cost_so_far))}${row("Vorauszahlungen bisher", euro(e.paid_so_far))}</div>
        <p class="small muted">${share === null ? "Warmwasser, " : ""}Wasser und feste Kosten sehen Sie unten als Vorschau; genau abgerechnet wird mit der Abrechnung.</p>
      </section>
      <section class="card">
        <h2>Strom</h2>
        <div class="list">
          ${row("Heizung", euro(e.heating.cost), kwh(e.heating.kwh))}
          ${share === null
            ? row("Warmwasser", "", `${kwh(e.hot_water.kwh)} im ganzen Haus, Ihr Anteil steht nach der Ablesung fest`)
            : row("Warmwasser", euro(Number(e.hot_water.cost) * Number(share)), `${kwh(e.hot_water.kwh)} im ganzen Haus, Anteil geschätzt`)}
          ${e.household ? row("Haushaltsstrom", euro(e.household.cost), kwh(e.household.kwh)) : nothing}
          ${e.heating_pump ? row("Umwälzpumpe", euro(e.heating_pump.cost), `${kwh(e.heating_pump.kwh)}, zählt zur Heizung`) : nothing}
          ${e.circulation_pump ? row("Zirkulationspumpe", "", `${kwh(e.circulation_pump.kwh)}, zählt zum Warmwasser`) : nothing}
        </div>
      </section>
      ${heatingChart(e.monthly)}${this.renderFixed()}</div>`;
  }

  /** Fixed costs as they are now, each with its part of all of them. */
  private renderFixed() {
    const fixed = [...this.state!.fixed].sort((a, b) => Number(b.monthly) - Number(a.monthly));
    if (!fixed.length) return nothing;
    const total = fixed.reduce((sum, f) => sum + Number(f.monthly), 0);
    const part = (f: Fixed) => (total ? (Number(f.monthly) / total) * 100 : 0);
    return html`<section class="card">
      <div class="row"><h2 class="grow">Feste Kosten</h2><span class="num">${euro(total)} im Monat</span></div>
      <div class="list capped">${fixed.map((f) => html`<div class="stack" style="gap:6px">
        <div class="row"><span class="grow">${f.name}</span><span class="num">${euro(f.monthly)}</span></div>
        <div class="bar" role="img" aria-label="${Math.round(part(f))} Prozent der festen Kosten"><span style="width:${Math.max(2, part(f))}%"></span></div>
        <div class="small muted">${f.water ? waterNote(f) : html`${Math.round(part(f))} % · Haus ${euro(f.rate.amount)} ${interval(f.rate.every)}, Ihr Anteil ${plain(f.tenant_units)} von ${plain(f.total_units)} ${f.key}`}</div>
      </div>`)}</div>
      <p class="small muted">Ihr Anteil in einem durchschnittlichen Monat, nach den aktuellen Beträgen.</p>
    </section>`;
  }

  // ---- page ----

  private renderTab() {
    const s = this.state!;
    if (this.tab === "archive") return bills(s.bills, s.role === "tenant", this.bill, (id) => (this.bill = id), (b) => this.run(() => this.api.open(`/bills/${b.id}/pdf`)), (b) => this.run(() => this.api.open(`/bills/${b.id}/landlord`)));
    if (!s.period) return s.role === "landlord" ? landlord.setup(this) : html`<section class="card center"><h2>Bald geht es los</h2><p class="muted">Ihr Vermieter richtet die Nebenkosten gerade ein.</p></section>`;
    switch (this.tab) {
      case "readings": return this.renderReadings();
      case "now": return this.renderNow();
      case "rooms": return landlord.rooms(this);
      case "costs": return landlord.costs(this);
      case "settings": return landlord.settings(this);
      case "bill": return landlord.bill(this);
      default: return landlord.overview(this);
    }
  }

  render() {
    const s = this.state;
    const shown = s && !(this.reading && this.tab === "readings");
    return html`<span class="probe" hidden></span><div class="wrap ${s?.role ?? ""}">
      ${shown || !s ? html`<div class="row">
        ${this.narrow ? html`<button class="btn quiet sm" aria-label="Menü" @click=${() => this.dispatchEvent(new CustomEvent("hass-toggle-menu", { bubbles: true, composed: true }))}>${icon("menu")}</button>` : nothing}
        <div class="grow"><h1>Nebenkosten</h1>${s?.role === "landlord" && s.period ? html`<p class="muted">${date(s.period.start_on)} bis ${date(s.period.end_on)}</p>` : nothing}</div></div>` : nothing}
      ${this.failed ? html`<section class="card" role="alert"><div class="head"><p class="grow">${this.failed}</p><button class="btn quiet sm" @click=${() => this.load()}>Erneut versuchen</button></div></section>` : nothing}
      ${shown ? html`<div class="tabs" role="tablist">${tabs[s.role].map(([id, name]) => html`<button role="tab" aria-selected=${this.tab === id} @click=${() => this.go(id)}>${name}</button>`)}</div>` : nothing}
      ${s ? this.renderTab() : this.failed ? nothing : html`<section class="card center"><p class="muted">Wird geladen …</p></section>`}
    </div>
    ${this.dialog ? this.renderDialog(this.dialog) : this.picker ? this.renderPicker(this.picker) : nothing}
    ${this.reset ? this.renderReset(this.reset) : nothing}`;
  }

  private renderReset(r: NonNullable<Panel["reset"]>) {
    const pct = r.total ? Math.round((r.done / r.total) * 100) : 0;
    return html`<dialog open style="max-width:420px"><div class="stack" style="gap:12px;padding:4px">
      <h2 style="font-size:20px">${r.error ? "Fehler" : r.running ? "System wird zurückgesetzt" : "Fertig"}</h2>
      ${r.error
        ? html`<p class="bad">${r.error}</p><button class="btn" @click=${() => (this.reset = null)}>Schließen</button>`
        : html`<p class="muted">${r.phase} ${r.total ? `(${r.done}/${r.total})` : ""}</p>
          <div class="bar"><span style="width:${Math.max(3, pct)}%"></span></div>
          <p class="small muted">Bitte nicht schließen. Die Seite lädt neu, sobald alles leer ist.</p>`}
    </div></dialog>`;
  }

  static styles = [style, css`.probe { color: var(--accent); }`];
}
customElements.define("ha-utility-bill", Panel);
