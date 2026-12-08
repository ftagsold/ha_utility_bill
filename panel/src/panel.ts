// Panel inside Home Assistant. Which side is shown depends on the instance it runs in.

import { LitElement, html, nothing, css } from "lit";
import { Api, date, dayMonth, endOf, entityName, entityValue, euro, kwh, month, number, parse, startOf, todo, usage, type Hass, type HassEntity, type Meter, type State } from "./lib";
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
}
interface Dialog {
  title: string;
  text?: string;
  fields: Field[];
  confirm?: string;
  remove?: () => Promise<unknown>;
  submit: (values: Record<string, string>) => Promise<unknown>;
}
interface Picker {
  title: string;
  hint: string;
  accept: (e: HassEntity) => boolean;
  first?: (e: HassEntity) => boolean;
  taken: string[];
  submit: (id: string) => Promise<unknown>;
}
type Tab = "settings" | "overview" | "readings" | "rooms" | "costs" | "bill" | "archive" | "now";

const tabs: Record<string, [Tab, string][]> = {
  tenant: [["now", "Aktuell"], ["readings", "Ablesung"], ["archive", "Abrechnungen"]],
  landlord: [["overview", "Übersicht"], ["readings", "Ablesung"], ["rooms", "Räume"], ["costs", "Kosten"], ["bill", "Abrechnung"], ["archive", "Archiv"], ["settings", "Einstellungen"]],
};

export class Panel extends LitElement {
  static properties = {
    hass: { attribute: false }, narrow: { type: Boolean }, panel: { attribute: false },
    state: { state: true }, failed: { state: true }, tab: { state: true }, reading: { state: true }, room: { state: true }, bill: { state: true },
    dialog: { state: true }, picker: { state: true }, search: { state: true }, dialogError: { state: true }, busy: { state: true },
  };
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
  declare dialogError: string;
  declare busy: boolean;

  api = new Api(undefined as unknown as Hass);
  private timer = 0;
  private request = 0;
  private themed = "";

  constructor() {
    super();
    this.state = this.tab = this.reading = this.dialog = this.picker = null;
    this.room = this.bill = null;
    this.failed = this.dialogError = this.search = "";
    this.busy = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.timer = window.setInterval(() => this.refresh(), 30_000);
    document.addEventListener("visibilitychange", this.refresh);
    if (this.hass) void this.load();
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    clearInterval(this.timer);
    document.removeEventListener("visibilitychange", this.refresh);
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
      this.tab ??= tabs[state.role][0][0];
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
    const view = this.renderRoot.querySelector<ReadingView>("ub-reading");
    if (view?.unsaved && !confirm("Das Foto ist noch nicht gespeichert. Trotzdem verlassen?")) return;
    this.reading = null;
    this.room = this.bill = null;
    this.tab = tab;
    window.scrollTo(0, 0);
    void this.load();
  }

  read(meter: Meter) {
    const kind = todo(meter, this.state!.period!.open) ?? (endOf(meter) ? "end" : "start");
    this.reading = { meter: meter.id, kind };
    this.tab = "readings";
    window.scrollTo(0, 0);
  }

  async editRoom(id: number) {
    this.room = id;
    await this.updateComplete;
    this.renderRoot.querySelector("#room")?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  }

  ask(dialog: Dialog) {
    this.dialogError = "";
    this.dialog = dialog;
  }

  choose(picker: Picker) {
    this.dialogError = this.search = "";
    this.picker = picker;
  }

  // ---- dialog ----

  private renderPicker(p: Picker) {
    const words = this.search.toLowerCase().split(/\s+/).filter(Boolean);
    const found = Object.values(this.hass.states)
      .filter((e) => p.accept(e) && !p.taken.includes(e.entity_id))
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
        this.picker = null;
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
        <label class="field">Suchen<input type="search" autocomplete="off" autofocus .value=${this.search} @input=${(e: Event) => (this.search = (e.target as HTMLInputElement).value)}></label>
        ${this.dialogError ? html`<p class="bad" role="alert">${this.dialogError}</p>` : nothing}
        <div class="list" style="max-height:45vh;overflow-y:auto">
          ${found.slice(0, 100).map(({ e, name }) => html`<button type="button" class="plain row" ?disabled=${this.busy} @click=${() => pick(e.entity_id)}>
            <div class="grow">${name}<div class="small muted">${e.entity_id}</div></div><span class="num">${entityValue(e)}</span></button>`)}
          ${found.length ? nothing : html`<p class="muted">Nichts Passendes gefunden.</p>`}
          ${found.length > 100 ? html`<p class="small muted">Es gibt noch mehr, bitte genauer suchen.</p>` : nothing}
        </div>
        <div class="row end"><button type="button" class="btn quiet" @click=${close}>Abbrechen</button></div>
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

  private renderDialog(d: Dialog) {
    const control = (f: Field) => {
      if (f.type === "lines") return html`<textarea name=${f.name} rows="3" .value=${f.value ?? ""}></textarea>`;
      if (f.type === "select") return html`<select name=${f.name}>${f.options!.map(([v, l]) => html`<option value=${v} ?selected=${v === f.value}>${l}</option>`)}</select>`;
      const numeric = f.type === "money" || f.type === "number" || f.type === "meter";
      return html`<input name=${f.name} type=${f.type === "date" ? "date" : "text"} inputmode=${numeric ? "decimal" : "text"} autocomplete="off" .value=${f.value ?? ""}>`;
    };
    return html`<dialog aria-labelledby="title" @cancel=${(e: Event) => { e.preventDefault(); if (!this.busy) this.dialog = null; }}>
      <form novalidate @submit=${this.submit}>
        <h2 id="title" style="font-size:20px">${d.title}</h2>
        ${d.text ? html`<p class="muted">${d.text}</p>` : nothing}
        ${d.fields.map((f) => html`<label class="field">${f.label}${control(f)}</label>`)}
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
          @back=${() => this.go("readings")} @saved=${() => this.saved(meter)}></ub-reading>`]}`;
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
    const other = s.meters.filter((m) => m.party !== s.role);
    return html`${header}${this.renderRooms(own)}
      ${other.length ? html`<h1 style="font-size:20px">Zähler der Mieter</h1>${this.renderRooms(other)}` : nothing}`;
  }

  private renderRooms(meters: Meter[]) {
    const open = this.state!.period!.open;
    const groups = Map.groupBy(meters, (m) => m.room_id);
    return html`<div class="grid2">${[...groups.values()].map((list) => html`<section class="card"><h2>${list[0].room}</h2><div class="list">
      ${list.map((m) => {
        const need = todo(m, open);
        const end = endOf(m);
        const start = startOf(m);
        const hint = end ? `${number(usage(m, Number(end.value)), m.decimals)} m³ verbraucht` : start ? `Anfang ${number(start.value, m.decimals)}` : "Anfangsstand fehlt";
        const text = html`<span class="dot ${m.water}"></span><div class="grow">${m.label}<div class="small muted">${hint}</div></div>`;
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
    else window.scrollTo(0, 0);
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
        <p class="small muted">${share === null ? "Warmwasser, Wasser" : "Wasser"} und feste Kosten kommen mit der Abrechnung dazu.</p>
      </section>
      <section class="card">
        <h2>Strom</h2>
        <div class="list">
          ${row("Heizung", euro(e.heating.cost), kwh(e.heating.kwh))}
          ${share === null
            ? row("Warmwasser", "", `${kwh(e.hot_water.kwh)} im ganzen Haus, Ihr Anteil steht nach der Ablesung fest`)
            : row("Warmwasser", euro(Number(e.hot_water.cost) * Number(share)), `${kwh(e.hot_water.kwh)} im ganzen Haus, Anteil geschätzt`)}
          ${e.household ? row("Haushaltsstrom", euro(e.household.cost), kwh(e.household.kwh)) : nothing}
        </div>
      </section>
      ${heatingChart(e.monthly)}</div>`;
  }

  // ---- page ----

  private renderTab() {
    const s = this.state!;
    if (this.tab === "archive") return bills(s.bills, s.role === "tenant", this.bill, (id) => (this.bill = id), (b) => this.run(() => this.api.open(`/bills/${b.id}/pdf`)));
    if (this.tab === "settings") return landlord.settings(this);
    if (!s.period) return s.role === "landlord" ? landlord.setup(this) : html`<section class="card center"><h2>Bald geht es los</h2><p class="muted">Ihr Vermieter richtet die Nebenkosten gerade ein.</p></section>`;
    switch (this.tab) {
      case "readings": return this.renderReadings();
      case "now": return this.renderNow();
      case "rooms": return landlord.rooms(this);
      case "costs": return landlord.costs(this);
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
    ${this.dialog ? this.renderDialog(this.dialog) : this.picker ? this.renderPicker(this.picker) : nothing}`;
  }

  static styles = [style, css`.probe { color: var(--accent); }`];
}
customElements.define("ha-utility-bill", Panel);
