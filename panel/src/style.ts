import { css } from "lit";

// colors come from the theme of the Home Assistant instance
export const style = css`
  :host {
    --card: var(--ha-card-background, var(--card-background-color, #fff));
    --ink: var(--primary-text-color, #212121);
    --muted: var(--secondary-text-color, #727272);
    --line: var(--divider-color, #e0e0e0);
    --accent: var(--primary-color, #d9480f);
    --on: var(--ub-on-accent, #fff);
    --tint: color-mix(in srgb, var(--accent) 16%, var(--card));
    --soft: color-mix(in srgb, var(--ink) 7%, var(--card));
    --ok: color-mix(in srgb, var(--success-color, #43a047) 70%, var(--ink));
    --oktint: color-mix(in srgb, var(--success-color, #43a047) 16%, var(--card));
    --bad: var(--error-color, #db4437);
    --heat: var(--graph-color-1, var(--accent));
    --cold: var(--graph-color-2, #228be6);
    --past: color-mix(in srgb, var(--ink) 28%, var(--card));
    --radius: var(--ha-card-border-radius, 20px);
    display: block; min-height: 100vh; box-sizing: border-box; color: var(--ink);
    background: var(--lovelace-background, var(--primary-background-color, #fafafa));
    font: 400 15px/1.45 var(--ha-font-family-body, Roboto, sans-serif); font-variant-numeric: tabular-nums;
    padding: calc(20px + env(safe-area-inset-top)) calc(16px + env(safe-area-inset-right)) calc(32px + env(safe-area-inset-bottom)) calc(16px + env(safe-area-inset-left));
  }
  * { box-sizing: border-box; }
  h1 { font-size: 24px; line-height: 1.2; font-weight: 700; margin: 0; letter-spacing: -0.01em; }
  h2 { font-size: 16px; font-weight: 500; margin: 0; }
  h3 { font-size: 14px; font-weight: 500; margin: 0; }
  p { margin: 0; }
  .wrap { width: 100%; max-width: 1120px; margin: 0 auto; display: flex; flex-direction: column; gap: 16px; }
  .card { background: var(--card); border-radius: var(--radius); padding: 20px; box-shadow: var(--ha-card-box-shadow, 0 1px 3px rgba(0, 0, 0, 0.08)); display: flex; flex-direction: column; gap: 14px; min-width: 0; }
  .muted { color: var(--muted); }
  .small { font-size: 13px; }
  .bad { color: var(--bad); }
  .num { font-weight: 500; white-space: nowrap; }
  .big { font-size: 40px; line-height: 1.1; font-weight: 700; letter-spacing: -0.02em; color: var(--accent); white-space: nowrap; }
  .mid { font-size: 26px; font-weight: 500; white-space: nowrap; }
  .row { display: flex; align-items: center; gap: 12px; }
  .grow { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .end { justify-content: flex-end; flex-wrap: wrap; }
  .center { align-items: center; text-align: center; padding: 32px 20px; }
  .plain { border: 0 solid var(--line); background: none; text-align: left; cursor: pointer; width: 100%; }
  .list { display: flex; flex-direction: column; }
  .list > *, .list > .plain { padding: 14px 0; }
  .list > * + * { border-top: 1px solid var(--line); }
  .list > .plain + .plain, .list > * + .plain { border-top-width: 1px; }
  .list > :first-child { padding-top: 0; }
  .list > :last-child { padding-bottom: 0; }
  .tabs { display: flex; gap: 4px; background: var(--card); border-radius: 16px; padding: 4px; box-shadow: var(--ha-card-box-shadow, 0 1px 3px rgba(0, 0, 0, 0.08)); overflow-x: auto; scrollbar-width: none; }
  button { font: inherit; color: inherit; }
  .tabs button { flex: 1; min-height: 44px; padding: 0 14px; border: 0; border-radius: 12px; background: none; color: var(--muted); font-weight: 500; font-size: 14px; white-space: nowrap; cursor: pointer; }
  .tabs button:is([aria-selected="true"], [aria-pressed="true"]) { background: var(--tint); color: var(--accent); }
  .seg { display: inline-flex; align-self: flex-start; gap: 2px; padding: 3px; border-radius: 12px; background: var(--line); max-width: 100%; overflow-x: auto; scrollbar-width: none; }
  .seg button { min-height: 36px; padding: 0 12px; border: 0; border-radius: 9px; background: none; color: var(--muted); font: inherit; font-size: 13px; font-weight: 500; white-space: nowrap; cursor: pointer; }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 8px; }
  .chip { min-height: 32px; padding: 0 12px; border: 0; border-radius: 16px; background: var(--line); color: var(--ink); font: inherit; font-size: 13px; font-weight: 500; cursor: pointer; }
  .chip[aria-pressed="true"] { background: var(--card); color: var(--accent); box-shadow: inset 0 0 0 1px var(--accent); }
  .seg button[aria-pressed="true"] { background: var(--card); color: var(--accent); box-shadow: 0 1px 2px rgba(0, 0, 0, 0.12); }
  .btn { min-height: 48px; border: 0; border-radius: 14px; padding: 0 20px; font-weight: 500; background: var(--accent); color: var(--on); display: inline-flex; align-items: center; justify-content: center; gap: 8px; cursor: pointer; white-space: nowrap; }
  .btn.quiet { background: var(--soft); color: var(--ink); }
  .btn.sm { min-height: 44px; padding: 0 14px; font-size: 14px; }
  .btn.lg { min-height: 56px; }
  .btn:disabled { opacity: 0.5; cursor: default; }
  :is(button, input, select, textarea, [tabindex]):focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .bar { height: 8px; border-radius: 4px; background: var(--soft); overflow: hidden; }
  .bar > * { display: block; height: 100%; border-radius: 4px; background: var(--accent); transition: width 0.3s; }
  .tag { font-size: 12px; font-weight: 500; padding: 4px 10px; border-radius: 99px; background: var(--soft); color: var(--muted); white-space: nowrap; }
  .tag.ok { background: var(--oktint); color: var(--ok); }
  .tag.todo { background: var(--tint); color: var(--accent); }
  .tag.low { background: color-mix(in srgb, var(--bad) 16%, var(--card)); color: color-mix(in srgb, var(--bad) 80%, var(--ink)); }
  .gauge { position: relative; height: 8px; border-radius: 4px; background: var(--soft); margin: 6px 0; }
  .gauge > span { display: block; height: 100%; border-radius: 4px; background: var(--accent); }
  .gauge > i { position: absolute; top: -5px; bottom: -5px; width: 3px; margin-left: -1.5px; border-radius: 2px; background: var(--ink); }
  .check { width: 64px; height: 64px; border-radius: 50%; background: var(--oktint); color: var(--ok); display: grid; place-items: center; }
  .check .ic { width: 32px; height: 32px; }
  .dot { display: inline-block; width: 10px; height: 10px; border-radius: 3px; flex: none; }
  .cold { background: var(--cold); }
  .warm { background: var(--heat); }
  .prev { background: var(--past); }
  .field { display: flex; flex-direction: column; gap: 6px; font-size: 13px; color: var(--muted); font-weight: 500; min-width: 0; }
  .field :is(input, select, textarea) { min-height: 48px; width: 100%; min-width: 0; border: 1px solid var(--line); border-radius: 12px; padding: 0 14px; background: var(--card); color: var(--ink); color-scheme: var(--ub-scheme, light); font: 500 16px/1.4 inherit; font-family: inherit; font-size: 16px; font-weight: 500; font-variant-numeric: tabular-nums; }
  .field textarea { padding: 12px 14px; resize: vertical; }
  .field input.value { font-size: 32px; font-weight: 700; min-height: 68px; }
  /* rows without gaps: equal heights, and a card that is alone in its row takes all of it */
  .grid2, .grid3 { display: flex; flex-wrap: wrap; align-items: stretch; gap: 16px; }
  .grid2 > * { flex: 1 1 min(400px, 100%); }
  .grid3 > * { flex: 1 1 min(220px, 100%); }
  .stack > :last-child { flex: 1; }
  /* the kWh list grows so the "Zwischenstand" button lines up at the bottom across neighbours */
  .meter-card > :last-child { flex: 0; }
  .meter-card > .list { flex: 1; }
  /* what a taller neighbour leaves over goes into the rows */
  .card > .list { flex: 1; }
  .card > .list > * { flex: 1 0 auto; }
  /* costs as a table that folds into cards on small screens */
  .costs { display: grid; grid-template-columns: minmax(0, 1.5fr) minmax(0, 1.4fr) minmax(0, 0.9fr) minmax(0, 0.9fr) auto; column-gap: 16px; }
  .costs > .line { display: contents; }
  .costs .cell { padding: 14px 0; border-top: 1px solid var(--line); display: flex; flex-direction: column; justify-content: center; gap: 2px; min-width: 0; overflow-wrap: anywhere; }
  .costs .cell.r { align-items: flex-end; text-align: right; }
  .costs .cell.actions { flex-direction: row; align-items: center; justify-content: flex-end; gap: 8px; }
  .costs .heading .cell { border-top: 0; padding-top: 0; padding-bottom: 8px; font-size: 13px; color: var(--muted); }
  .costs .history { grid-column: 1 / -1; padding: 0 0 12px; }
  .costs .history summary { cursor: pointer; width: max-content; padding: 2px 0 10px; }
  .accent { color: var(--accent); }
  @media (max-width: 760px) {
    .costs { grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); }
    .costs .heading { display: none; }
    .costs .cell:nth-child(n + 3) { border-top: 0; padding-top: 0; }
    .costs .cell.actions { grid-column: 1 / -1; justify-content: flex-start; }
  }
  /* histories: rows keep their height, long ones scroll inside the card */
  .list.capped { flex: 0 1 auto; max-height: 300px; overflow-y: auto; overscroll-behavior: contain; scrollbar-width: thin; }
  .card > .list.capped > *, .list.capped > * { flex: none; }
  /* long lists in two columns */
  .list.two { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(400px, 100%), 1fr)); column-gap: 40px; }
  .list.two > * { padding: 14px 0; border-top: 1px solid var(--line); }
  .list.two > :last-child:nth-child(odd) { grid-column: 1 / -1; }
  .card > .btn:last-child { margin-top: auto; }
  .stack { display: flex; flex-direction: column; gap: 16px; }
  .head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 16px; }
  .head > .grow { flex: 1 1 220px; }
  .pair { display: flex; flex-direction: column; gap: 4px; margin-top: 6px; }
  .pair span { height: 9px; border-radius: 0 4px 4px 0; display: block; }
  .cols { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: 6px; flex: 1; min-height: 140px; max-height: 220px; border-bottom: 1px solid var(--line); }
  .cols > * { display: flex; flex-direction: column; justify-content: flex-end; align-items: center; min-height: 0; }
  .cols small { font-size: 11px; line-height: 18px; color: var(--muted); white-space: nowrap; letter-spacing: -0.02em; }
  .cols i { width: 100%; background: var(--heat); border-radius: 4px 4px 0 0; }
  .colnames { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: 6px; text-align: center; font-size: 11px; color: var(--muted); }
  .scroll { overflow-x: auto; }
  table { border-collapse: collapse; width: 100%; font-size: 14px; }
  th { text-align: left; font-size: 12px; font-weight: 500; color: var(--muted); padding: 0 12px 8px 0; white-space: nowrap; }
  td { padding: 8px 12px 8px 0; border-top: 1px solid var(--line); }
  .r { text-align: right; }
  .ic { width: 20px; height: 20px; fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; flex: none; }
  .setting { display: flex; flex-wrap: wrap; gap: 12px 32px; }
  .setting > :first-child { flex: 1 1 260px; }
  .setting > :last-child { flex: 2 1 min(420px, 100%); min-width: 0; display: flex; flex-direction: column; gap: 12px; justify-content: center; }
  .photo { width: 100%; max-height: 60vh; object-fit: contain; border-radius: 16px; background: #1b1b1b; }
  dialog { border: 0; border-radius: var(--radius); padding: 0; width: min(480px, calc(100vw - 32px)); max-height: calc(100dvh - 48px); background: var(--card); color: var(--ink); }
  dialog::backdrop { background: rgba(0, 0, 0, 0.5); }
  dialog form { padding: 24px; display: flex; flex-direction: column; gap: 16px; }
  @media (min-width: 768px) {
    :host { padding: 32px 40px; }
    .wrap { gap: 24px; }
    .grid2, .grid3, .stack { gap: 24px; }
  }
`;
