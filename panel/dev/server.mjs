// Development only: stands in for Home Assistant and WebDAV.
// node panel/dev/server.mjs <landlord.sock> <tenant.sock>   then open http://127.0.0.1:8199/?role=tenant
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import { dirname, join, normalize } from "node:path";

const sockets = { landlord: process.argv[2], tenant: process.argv[3] };
const theme = {
  "ha-card-border-radius": "20px", "ha-card-box-shadow": "0 1px 3px rgba(0, 0, 0, 0.08)", "graph-color-1": "#e8590c", "graph-color-2": "#228be6",
  modes: {
    light: { "primary-color": "#d9480f", "lovelace-background": "linear-gradient(160deg, #fff1e3 0%, #f6f3ef 45%, #e6f1fa 100%) fixed", "card-background-color": "#ffffff" },
    dark: { "primary-color": "#ff922b", "lovelace-background": "linear-gradient(160deg, #2a1c12 0%, #161412 45%, #121a22 100%) fixed", "card-background-color": "#24211e" },
  },
};
const page = `<!doctype html><html lang="de"><meta charset="utf-8"><meta name="viewport" content="width=device-width, viewport-fit=cover"><style>body{margin:0}</style><body><script type="module">
const q = new URLSearchParams(location.search), role = q.get("role") ?? "landlord", dark = q.has("dark");
if (dark) for (const [k, v] of Object.entries({ "primary-text-color": "#e1e1e1", "secondary-text-color": "#9b9b9b", "divider-color": "rgba(225,225,225,.12)" })) document.documentElement.style.setProperty("--" + k, v);
await import("/" + role + "/panel.js");
const p = document.createElement("ha-utility-bill");
p.hass = {
  states: Object.fromEntries([
    ["input_number.strompreis", "0.31", { friendly_name: "Strompreis", unit_of_measurement: "€/kWh" }],
    ["sensor.hp_heating", "4210.5", { friendly_name: "Wärmepumpe Heizen", unit_of_measurement: "kWh", device_class: "energy", state_class: "total_increasing" }],
    ["sensor.hp_rod", "81200", { friendly_name: "Heizstab", unit_of_measurement: "Wh", device_class: "energy", state_class: "total_increasing" }],
    ["sensor.hp_water", "1890.1", { friendly_name: "Wärmepumpe Warmwasser", unit_of_measurement: "kWh", device_class: "energy", state_class: "total_increasing" }],
    ["sensor.power", "850", { friendly_name: "Leistung", unit_of_measurement: "W", device_class: "power" }],
    ["sensor.temp", "20", { friendly_name: "Temperatur", unit_of_measurement: "°C", device_class: "temperature" }],
  ].map(([entity_id, state, attributes]) => [entity_id, { entity_id, state, attributes }])),
  themes: { darkMode: dark, themes: { Mieter: ${JSON.stringify(theme)} } },
  fetchWithAuth: (path, init) => fetch(path.replace("/api/utility_billing", "/" + role), init),
  callWS: async (m) => ({ path: m.path.replace("/api/utility_billing", "/" + role) }),
};
p.panel = { config: { theme: "Mieter" } };
p.narrow = innerWidth < 870;
p.addEventListener("hass-notification", (e) => alert(e.detail.message));
document.body.append(p);
</script>`;

// WebDAV in memory, or in DAV_DIR so photos and PDFs survive a restart
const store = process.env.DAV_DIR;
const files = new Map();
const folders = new Set(["/dav"]);
const onDisk = (url) => {
  const path = normalize(join(store, decodeURIComponent(url)));
  if (!path.startsWith(normalize(store))) throw new Error("outside");
  return path;
};
const dav = {
  mkcol: (url) => {
    if (!store) { const had = folders.has(url); folders.add(url); return !had; }
    try { mkdirSync(onDisk(url)); return true; } catch { return false; }
  },
  put: (url, body) => {
    if (!store) return files.set(url, body);
    mkdirSync(dirname(onDisk(url)), { recursive: true });
    writeFileSync(onDisk(url), body);
  },
  get: (url) => {
    if (!store) return files.get(url);
    try { return readFileSync(onDisk(url)); } catch { return undefined; }
  },
  delete: (url) => (store ? rmSync(onDisk(url), { recursive: true, force: true }) : files.delete(url)),
};
http.createServer((req, res) => {
  const [, first] = req.url.split("/");
  if (first === "dav") {
    const chunks = [];
    req.on("data", (c) => chunks.push(c)).on("end", () => {
      if (req.method === "MKCOL") { res.statusCode = dav.mkcol(req.url) ? 201 : 405; return res.end(); }
      if (req.method === "PUT") { dav.put(req.url, Buffer.concat(chunks)); res.statusCode = 201; return res.end(); }
      if (req.method === "DELETE") { dav.delete(req.url); res.statusCode = 204; return res.end(); }
      const body = dav.get(req.url);
      res.statusCode = body ? 200 : 404;
      res.end(body);
    });
  } else if (req.url.endsWith("/panel.js")) {
    // fresh from the build, without rebuilding the service
    res.setHeader("content-type", "text/javascript");
    res.end(readFileSync(new URL("../dist/panel.js", import.meta.url)));
  } else if (sockets[first]) {
    const up = http.request({ socketPath: sockets[first], path: req.url.slice(first.length + 1), method: req.method, headers: { ...req.headers, "x-user": first } }, (r) => { res.writeHead(r.statusCode, r.headers); r.pipe(res); });
    up.on("error", () => { res.statusCode = 502; res.end(); });
    req.pipe(up);
  } else { res.setHeader("content-type", "text/html"); res.end(page); }
}).listen(Number(process.env.PORT ?? 8199), process.env.HOST ?? "127.0.0.1");
