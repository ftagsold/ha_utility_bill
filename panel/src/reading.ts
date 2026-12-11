// One meter: take a photo, drag the frame over the digits, check the value, save.

import { LitElement, html, nothing, css } from "lit";
import { Api, baseOf, date, endOf, number, parse, plain, startOf, usage, type Meter } from "./lib";
import { style } from "./style";
import { icon } from "./ui";

interface Frame { x: number; y: number; w: number; h: number }

const LONGEST = 2000;
const SMALLEST = 0.06;

const jpeg = (canvas: HTMLCanvasElement) =>
  new Promise<Blob>((resolve, reject) => canvas.toBlob((b) => (b ? resolve(b) : reject(new Error("Das Foto lässt sich nicht verarbeiten."))), "image/jpeg", 0.85));

/** Any photo the browser can show becomes a JPEG of reasonable size, upright. */
async function load(file: File): Promise<HTMLCanvasElement> {
  const url = URL.createObjectURL(file);
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    const scale = Math.min(1, LONGEST / Math.max(image.naturalWidth, image.naturalHeight));
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
    canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
    canvas.getContext("2d")!.drawImage(image, 0, 0, canvas.width, canvas.height);
    return canvas;
  } catch {
    throw new Error("Dieses Foto lässt sich nicht öffnen. Bitte ein anderes wählen.");
  } finally {
    URL.revokeObjectURL(url);
  }
}

export class ReadingView extends LitElement {
  static properties = {
    meter: { attribute: false }, kind: {}, progress: {}, api: { attribute: false }, open: { type: Boolean },
    photo: { state: true }, frame: { state: true }, value: { state: true }, guess: { state: true }, high: { state: true },
    looking: { state: true }, live: { state: true }, cameras: { state: true }, saving: { state: true }, error: { state: true }, stored: { state: true }, storedError: { state: true }, redo: { state: true }, busy: { state: true },
  };
  declare meter: Meter;
  declare kind: "start" | "end";
  declare progress: string;
  declare api: Api;
  /** Readings can still be changed. */
  declare open: boolean;
  declare photo: string | null;
  declare frame: Frame;
  declare value: string;
  declare guess: string | null;
  declare high: boolean;
  declare looking: "no" | "busy" | "nothing";
  declare saving: boolean;
  declare error: string;
  declare stored: string | null;
  declare storedError: string;
  declare redo: boolean;
  /** Decoding and shrinking the chosen photo, before the frame shows. */
  declare busy: boolean;

  /** Picture of the webcam is on screen. */
  declare live: boolean;
  declare cameras: string[];

  private stream: MediaStream | null = null;
  private opening = 0;
  private canvas: HTMLCanvasElement | null = null;
  private typed = false;
  private attempt = 0;
  private timer = 0;
  private drag: { mode: string; x: number; y: number; frame: Frame } | null = null;

  constructor() {
    super();
    this.cameras = [];
    this.reset();
    this.redo = false;
  }

  private reset() {
    if (this.photo) URL.revokeObjectURL(this.photo);
    clearTimeout(this.timer);
    this.stopCamera();
    this.attempt++;
    this.photo = null;
    this.frame = { x: 0.15, y: 0.43, w: 0.7, h: 0.14 };
    this.value = "";
    this.guess = null;
    this.high = false;
    this.looking = "no";
    this.saving = false;
    this.busy = false;
    this.error = "";
    this.canvas = null;
    this.typed = false;
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.reset();
    if (this.stored) URL.revokeObjectURL(this.stored);
    this.stored = null;
  }

  private get existing() {
    return this.kind === "start" ? startOf(this.meter) : endOf(this.meter);
  }

  /** Other numbers on screen while a photo is open would be lost, the panel asks first. */
  get unsaved() {
    return this.photo !== null;
  }

  connectedCallback() {
    super.connectedCallback();
    const file = this.existing?.file_id;
    if (file) {
      this.api.send("GET", `/files/${file}`).then((r) => r.blob()).then(
        (blob) => { if (this.isConnected) this.stored = URL.createObjectURL(blob); },
        (e) => (this.storedError = e.message),
      );
    }
  }

  // ---- photo ----

  private async pick(event: Event) {
    const input = event.target as HTMLInputElement;
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    this.busy = true;
    try {
      await this.use(await load(file));
    } catch (e) {
      this.busy = false;
      this.error = (e as Error).message;
    }
  }

  private async use(canvas: HTMLCanvasElement) {
    const blob = await jpeg(canvas);
    this.reset();
    this.canvas = canvas;
    this.photo = URL.createObjectURL(blob);
    await this.updateComplete;
    this.preview();
  }

  // ---- webcam ----

  /** Phones have a better camera app of their own, computers use the webcam if there is one. */
  private async shoot() {
    this.error = "";
    const media = navigator.mediaDevices;
    if (!media?.getUserMedia || matchMedia("(pointer: coarse)").matches) return this.choose("#camera");
    const found = await media.enumerateDevices().catch(() => []);
    if (!found.some((d) => d.kind === "videoinput")) return this.choose("#camera");
    await this.openCamera();
  }

  private async openCamera(device?: string) {
    this.stopCamera();
    const opening = ++this.opening;
    this.live = true;
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: false,
        video: { width: { ideal: 2560 }, height: { ideal: 1440 }, ...(device ? { deviceId: { exact: device } } : { facingMode: "environment" }) },
      });
      // left or switched in the meantime
      if (opening !== this.opening || !this.isConnected) return stream.getTracks().forEach((t) => t.stop());
      this.stream = stream;
      const track = stream.getVideoTracks()[0];
      track.addEventListener("ended", () => {
        if (this.stream !== stream) return;
        this.stopCamera();
        this.error = "Die Kamera wurde getrennt.";
      });
      // the list is complete only once the user has agreed
      const all = await navigator.mediaDevices.enumerateDevices();
      if (opening !== this.opening) return;
      this.cameras = all.filter((d) => d.kind === "videoinput").map((d) => d.deviceId);
      await this.updateComplete;
      const video = this.renderRoot.querySelector("video");
      if (video) video.srcObject = stream;
    } catch (e) {
      if (opening !== this.opening) return;
      this.stopCamera();
      this.error = (e as Error).name === "NotAllowedError"
        ? "Der Browser darf die Kamera nicht benutzen. Bitte erlauben oder ein vorhandenes Foto wählen."
        : "Die Kamera lässt sich nicht starten. Bitte ein vorhandenes Foto wählen.";
    }
  }

  private stopCamera() {
    this.opening++;
    this.stream?.getTracks().forEach((t) => t.stop());
    this.stream = null;
    this.live = false;
  }

  private switchCamera() {
    const current = this.stream?.getVideoTracks()[0]?.getSettings().deviceId ?? "";
    const next = this.cameras[(this.cameras.indexOf(current) + 1) % this.cameras.length];
    void this.openCamera(next);
  }

  private async snap() {
    const video = this.renderRoot.querySelector("video");
    if (!video?.videoWidth) return;
    const scale = Math.min(1, LONGEST / Math.max(video.videoWidth, video.videoHeight));
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(video.videoWidth * scale);
    canvas.height = Math.round(video.videoHeight * scale);
    canvas.getContext("2d")!.drawImage(video, 0, 0, canvas.width, canvas.height);
    this.busy = true;
    try {
      await this.use(canvas);
    } catch (e) {
      this.busy = false;
      this.error = (e as Error).message;
    }
  }

  private webcam() {
    return html`
      <video class="photo" autoplay playsinline muted></video>
      <button class="btn lg" @click=${this.snap}>${icon("camera")}Auslösen</button>
      <div class="row">
        <button class="btn quiet grow" @click=${this.stopCamera}>Abbrechen</button>
        ${this.cameras.length > 1 ? html`<button class="btn quiet grow" @click=${this.switchCamera}>${icon("turn")}Andere Kamera</button>` : nothing}
      </div>`;
  }

  /** A quarter turn, for meters that are mounted sideways. */
  private async turn() {
    const old = this.canvas!;
    const canvas = document.createElement("canvas");
    [canvas.width, canvas.height] = [old.height, old.width];
    const context = canvas.getContext("2d")!;
    context.translate(canvas.width, 0);
    context.rotate(Math.PI / 2);
    context.drawImage(old, 0, 0);
    const blob = await jpeg(canvas);
    if (this.canvas !== old) return;
    URL.revokeObjectURL(this.photo!);
    this.canvas = canvas;
    this.photo = URL.createObjectURL(blob);
    this.frame = { x: 0.15, y: 0.43, w: 0.7, h: 0.14 };
    this.later();
  }

  private crop(): HTMLCanvasElement {
    const { x, y, w, h } = this.frame;
    const source = this.canvas!;
    const result = document.createElement("canvas");
    result.width = Math.max(1, Math.round(w * source.width));
    result.height = Math.max(1, Math.round(h * source.height));
    result.getContext("2d")!.drawImage(source, x * source.width, y * source.height, result.width, result.height, 0, 0, result.width, result.height);
    return result;
  }

  private preview() {
    const target = this.renderRoot.querySelector<HTMLCanvasElement>("canvas.zoom");
    if (!target || !this.canvas) return;
    const crop = this.crop();
    target.width = crop.width;
    target.height = crop.height;
    target.getContext("2d")!.drawImage(crop, 0, 0);
  }

  private start(event: PointerEvent, mode: string) {
    event.preventDefault();
    event.stopPropagation();
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    this.drag = { mode, x: event.clientX, y: event.clientY, frame: this.frame };
  }

  private move(event: PointerEvent) {
    if (!this.drag) return;
    const box = this.renderRoot.querySelector(".stage")!.getBoundingClientRect();
    this.shift(this.drag.mode, this.drag.frame, (event.clientX - this.drag.x) / box.width, (event.clientY - this.drag.y) / box.height);
  }

  private shift(mode: string, from: Frame, dx: number, dy: number) {
    const clamp = (v: number, low: number, high: number) => Math.min(high, Math.max(low, v));
    let { x, y, w, h } = from;
    if (mode === "move") {
      x = clamp(x + dx, 0, 1 - w);
      y = clamp(y + dy, 0, 1 - h);
    } else if (mode === "nw") {
      const [right, bottom] = [x + w, y + h];
      x = clamp(x + dx, 0, right - SMALLEST);
      y = clamp(y + dy, 0, bottom - SMALLEST / 2);
      [w, h] = [right - x, bottom - y];
    } else {
      w = clamp(w + dx, SMALLEST, 1 - x);
      h = clamp(h + dy, SMALLEST / 2, 1 - y);
    }
    this.frame = { x, y, w, h };
    this.preview();
  }

  private stop() {
    if (!this.drag) return;
    this.drag = null;
    this.later();
  }

  private key(event: KeyboardEvent) {
    const step: Record<string, [number, number]> = { ArrowLeft: [-0.01, 0], ArrowRight: [0.01, 0], ArrowUp: [0, -0.01], ArrowDown: [0, 0.01] };
    const delta = step[event.key];
    if (!delta) return;
    event.preventDefault();
    this.shift(event.shiftKey ? "se" : "move", this.frame, ...delta);
    this.later();
  }

  // ---- ocr ----

  private later() {
    clearTimeout(this.timer);
    this.timer = window.setTimeout(() => this.look(), 400);
  }

  private async look() {
    if (!this.canvas || this.typed || this.saving) return;
    const attempt = ++this.attempt;
    this.looking = "busy";
    let found: { value: string | null; high?: boolean } = { value: null };
    try {
      const form = new FormData();
      form.append("meter", String(this.meter.id));
      form.append("kind", this.kind);
      form.append("photo", await jpeg(this.crop()), "crop.jpg");
      found = await this.api.json("POST", "/ocr", form);
    } catch {
      // the value is then typed by hand
    }
    if (attempt !== this.attempt) return;
    if (this.typed) {
      this.looking = "no";
      return;
    }
    this.looking = found.value === null ? "nothing" : "no";
    this.guess = found.value;
    this.value = found.value === null ? "" : number(found.value, this.meter.decimals);
    this.high = !!found.high;
  }

  // ---- save ----

  private get parsed() {
    return parse(this.value, true);
  }

  private get used() {
    const value = this.parsed;
    return this.kind === "end" && value !== null ? usage(this.meter, Number(value)) : null;
  }

  private get problem() {
    const value = this.parsed;
    if (value === null) return this.value.trim() ? "Bitte nur die Zahl vom Zähler eintragen." : "";
    const base = baseOf(this.meter);
    if (this.kind === "end" && base && Number(value) < Number(base.value)) return `Das ist weniger als der Anfangsstand ${plain(base.value)}.`;
    return "";
  }

  private async save() {
    if (this.saving || this.parsed === null || this.problem || !this.canvas) return;
    this.saving = true;
    this.error = "";
    try {
      const form = new FormData();
      form.append("meter", String(this.meter.id));
      form.append("kind", this.kind);
      form.append("value", this.parsed);
      if (this.guess !== null) form.append("ocr", this.guess);
      form.append("photo", await jpeg(this.canvas), "photo.jpg");
      await this.api.send("POST", "/readings", form);
      this.reset();
      this.dispatchEvent(new CustomEvent("saved"));
    } catch (e) {
      // value and photo stay, so a retry needs nothing new
      this.saving = false;
      this.error = (e as Error).message;
    }
  }

  // ---- view ----

  private choose(id: string) {
    this.renderRoot.querySelector<HTMLInputElement>(id)!.click();
  }

  private inputs() {
    return html`
      <input id="camera" type="file" accept="image/*" capture="environment" hidden @change=${this.pick}>
      <input id="gallery" type="file" accept="image/*" hidden @change=${this.pick}>`;
  }

  render() {
    const existing = this.existing;
    return html`
      ${this.inputs()}
      <div class="row">
        <button class="btn quiet sm" aria-label="Zurück" @click=${() => this.dispatchEvent(new CustomEvent("back"))}>${icon("back")}</button>
        <div class="grow"><h1 style="font-size:20px">${this.meter.room}</h1>
          <div class="row small muted" style="gap:6px"><span class="dot ${this.meter.water}"></span>${this.meter.label}, ${this.kind === "start" ? "Anfangsstand" : "Endstand"}</div></div>
        <span class="small muted">${this.progress}</span>
      </div>
      ${this.busy ? this.working() : this.live ? this.webcam() : this.photo ? this.editor() : existing && !this.redo ? this.saved(existing) : this.empty()}`;
  }

  /** Decoding a phone photo can take a moment; say so instead of looking stuck. */
  private working() {
    return html`<section class="card center" aria-live="polite">
      <span class="check" style="background:var(--tint);color:var(--accent)">${icon("camera")}</span>
      <h2>Foto wird verarbeitet …</h2>
      <p class="muted">Einen Moment bitte.</p>
    </section>`;
  }

  private empty() {
    return html`<section class="card center">
      <span class="check" style="background:var(--tint);color:var(--accent)">${icon("camera")}</span>
      <h2>Foto vom Zähler</h2>
      <p class="muted">Möglichst gerade und nah, damit alle Ziffern gut zu sehen sind.</p>
      ${this.error ? html`<p class="bad" role="alert">${this.error}</p>` : nothing}
    </section>
    <button class="btn lg" @click=${this.shoot}>${icon("camera")}Foto aufnehmen</button>
    <button class="btn quiet" @click=${() => this.choose("#gallery")}>Vorhandenes Foto wählen</button>`;
  }

  private saved(r: NonNullable<ReturnType<typeof startOf>>) {
    return html`<section class="card">
      ${this.stored ? html`<img class="photo" src=${this.stored} alt="Foto des Zählers">` : nothing}
      ${this.storedError ? html`<p class="bad">${this.storedError}</p>` : nothing}
      <div class="row"><h2 class="grow">Zählerstand</h2><span class="mid">${number(r.value, this.meter.decimals)}</span></div>
      ${r.entered_by ? html`<p class="small muted">Eingetragen von ${r.entered_by} am ${date(r.entered_at.slice(0, 10))}</p>` : nothing}
      ${r.carried ? html`<p class="small muted">Stammt aus der letzten Abrechnung.</p>` : nothing}
    </section>
    ${r.carried || !this.open ? nothing : html`<button class="btn quiet" @click=${() => (this.redo = true)}>Neu ablesen</button>`}`;
  }

  private editor() {
    const f = this.frame;
    const { width, height } = this.canvas!;
    const problem = this.problem;
    const used = this.used;
    return html`
      <div class="stage" style="aspect-ratio:${width}/${height};width:min(100%, calc(55vh * ${width / height}))">
        <img src=${this.photo!} alt="Aufgenommenes Foto" draggable="false">
        <div class="frame" tabindex="0" role="group" aria-label="Rahmen um die Ziffern, mit Pfeiltasten verschieben"
          style="left:${f.x * 100}%;top:${f.y * 100}%;width:${f.w * 100}%;height:${f.h * 100}%"
          @keydown=${this.key} @pointerdown=${(e: PointerEvent) => this.start(e, "move")} @pointermove=${this.move} @pointerup=${this.stop} @pointercancel=${this.stop}>
          ${["nw", "se"].map((m) => html`<span class="handle ${m}" @pointerdown=${(e: PointerEvent) => this.start(e, m)} @pointermove=${this.move} @pointerup=${this.stop} @pointercancel=${this.stop}></span>`)}
        </div>
      </div>
      <div class="row"><p class="small muted grow">Rahmen genau auf alle Ziffern ziehen, an den Ecken anpassen</p>
        <button class="btn quiet sm" ?disabled=${this.saving} @click=${this.turn}>${icon("turn")}Drehen</button></div>
      <section class="card">
        <canvas class="zoom" role="img" aria-label="Vergrößerter Ausschnitt"></canvas>
        <div class="row"><h2 class="grow">Zählerstand</h2>
          <span aria-live="polite">${this.looking === "busy" ? html`<span class="tag">Wird gelesen …</span>`
            : this.guess !== null && !this.typed ? html`<span class="tag todo">Automatisch erkannt</span>`
            : this.looking === "nothing" && !this.typed ? html`<span class="tag">Nicht erkannt</span>` : nothing}</span></div>
        <label class="field">${this.guess !== null ? "Stimmt die Zahl mit dem Foto überein?" : `Zahl vom Zähler, ${this.meter.decimals} Stellen nach dem Komma`}
          <input class="value" inputmode="decimal" autocomplete="off" .value=${this.value} ?disabled=${this.saving}
            @input=${(e: Event) => { this.value = (e.target as HTMLInputElement).value; this.typed = this.value !== ""; this.high = false; if (this.looking === "busy") this.looking = "no"; }}></label>
        ${problem ? html`<p class="small bad">${problem}</p>` : nothing}
        ${used !== null && !problem ? html`<div class="row small"><span class="grow muted">Verbrauch seit der letzten Ablesung</span><span class="num">${number(used, this.meter.decimals)} m³</span></div>` : nothing}
        ${this.high ? html`<p class="small bad">Das ist ungewöhnlich viel. Bitte genau prüfen.</p>` : nothing}
        ${this.error ? html`<p class="bad" role="alert">${this.error}</p>` : nothing}
      </section>
      <button class="btn lg" ?disabled=${this.saving || this.parsed === null || !!problem} @click=${this.save}>${this.saving ? "Wird gespeichert …" : "Stimmt, speichern"}</button>
      <button class="btn quiet" ?disabled=${this.saving} @click=${this.shoot}>Neues Foto</button>`;
  }

  updated() {
    if (this.photo) this.preview();
  }

  static styles = [style, css`
    :host { padding: 0; min-height: 0; background: none; width: 100%; max-width: 640px; margin: 0 auto; display: flex; flex-direction: column; gap: 16px; }
    .stage { position: relative; align-self: center; border-radius: 16px; overflow: hidden; user-select: none; -webkit-user-select: none; }
    .stage img { display: block; width: 100%; height: 100%; -webkit-touch-callout: none; pointer-events: none; }
    .frame { position: absolute; border: 3px solid var(--accent); border-radius: 8px; box-shadow: 0 0 0 4000px rgba(0, 0, 0, 0.45); cursor: move; touch-action: none; }
    .handle { position: absolute; width: 44px; height: 44px; touch-action: none; }
    .handle::after { content: ""; position: absolute; inset: 13px; border-radius: 50%; background: var(--accent); border: 2px solid #fff; }
    .nw { left: -23px; top: -23px; cursor: nwse-resize; }
    .se { right: -23px; bottom: -23px; cursor: nwse-resize; }
    .zoom { width: 100%; max-height: 120px; object-fit: contain; border-radius: 12px; background: #1b1b1b; }
  `];
}
customElements.define("ub-reading", ReadingView);
