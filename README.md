<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/hero-dark.png">
    <img src="docs/hero-light.png" alt="Utility bills, done by your smart home. Three phones show meter list, meter photo with recognized reading, and finished bill.">
  </picture>
</p>

<h1 align="center">ha_utility_bill</h1>

<p align="center">
  Utility billing for landlords, right inside Home Assistant.<br>
  Tenants photograph their water meters. You click once. The bill is a PDF.
</p>

<p align="center">
  <img alt="Home Assistant" src="https://img.shields.io/badge/Home%20Assistant-panel-18bcf2?style=flat-square&logo=homeassistant&logoColor=white">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-service-d9480f?style=flat-square&logo=rust&logoColor=white">
  <img alt="PostgreSQL" src="https://img.shields.io/badge/PostgreSQL-data-4169e1?style=flat-square&logo=postgresql&logoColor=white">
  <img alt="Local OCR" src="https://img.shields.io/badge/OCR-100%25%20local-2f9e44?style=flat-square">
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-555?style=flat-square">
  <img alt="Language of the interface: German" src="https://img.shields.io/badge/interface-German-555?style=flat-square">
</p>

> [!NOTE]
> **Young project.** Please check your first bills by hand before you send them.

## What it does

| | |
|---|---|
| 📷 **Photo instead of typing** | Take a picture of the meter, local OCR fills in the reading. You only confirm. |
| 🏠 **Two sides, one system** | Tenants see their own meters, costs and bills. You see everything. |
| ⚡ **Live costs** | Electricity is charged at the price of the moment, from entities you pick in the panel. |
| ✅ **No forgotten reading** | The bill stays locked until every meter, invoice and amount is there. |
| 📄 **A bill worth sending** | Clean PDF with charts and a comparison with the year before. |
| 💶 **Next down payment** | Suggested from real costs, printed on the bill, visible to the tenants. |

## How it works

```mermaid
flowchart LR
    subgraph home["🏠 Home Assistant"]
        direction TB
        L["Landlord panel"]
        T["Tenant panel"]
        E["Meters and<br>electricity price"]
    end

    S(["⚙️ Billing service<br>Rust"])

    subgraph store["💾 Your own storage"]
        direction TB
        P[("PostgreSQL<br>readings, costs")]
        W[("WebDAV<br>photos, PDFs")]
    end

    L <--> S
    T <-->|"own data only"| S
    E -->|"every minute"| S
    S <--> P
    S <--> W

    classDef accent fill:#d9480f,stroke:#d9480f,color:#fff
    class S accent
```

Landlord and tenants reach the service through **separate sockets**. The tenant socket has no landlord functions at all, so there is nothing to bypass.

### One year

```mermaid
flowchart LR
    A["📅 Period starts"] --> B["⚡ Electricity<br>counts itself"]
    B --> C["📷 Everyone reads<br>their meters"]
    C --> D["🧾 You add invoices"]
    D --> E{"Complete?"}
    E -->|"not yet"| C
    E -->|"yes"| F["📄 One click,<br>PDF is ready"]
    F -->|"next year"| A

    classDef accent fill:#d9480f,stroke:#d9480f,color:#fff
    class F accent
```

## Who pays what

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/split-dark.svg">
  <img src="docs/split-light.svg" alt="Example bill. Tenants pay all of heating, and a share of hot water, water and sewage, property tax, insurance and waste: 1,669.40 of 3,253.12 euro.">
</picture>

| Cost | Tenants pay |
|---|---|
| Heating | all electricity used for heating |
| Hot water | electricity for hot water, by their share of warm water |
| Water and sewage | the supplier's invoice, by their share of all water |
| Household electricity | their own smart meter, if you resell electricity |
| Anything else | by floor area, persons or percent, as you like |

## For the landlord

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/landlord-dark.png">
  <img src="docs/landlord-light.png" alt="Landlord panel: overview of what is missing, and the finished bill ready to be created.">
</picture>

- **Rooms and meters:** any number of cold and warm meters per room, replaced meters included.
- **Entities:** pick price, heating and hot water meters in the panel. Wh, kWh, MWh, €/kWh and ct/kWh just work.
- **No sensor? Read by hand:** any electricity meter can be read by hand instead, with start, end and optional readings in between, and your own price per kWh from any date.
- **Invoices as they come:** monthly, quarterly or yearly, amounts may change. Each counts by its days in the period, and missing months are listed.
- **Safety net:** meters that jump, fall or go silent are reported instead of billed.
- **Tenant change:** new tenants never see bills or photos of the old ones.

## The bill

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/pdf-dark.png">
  <img src="docs/pdf-light.png" alt="Three pages of a bill: letter with the result, cost details, comparison with the previous period.">
</picture>

The letter fits a DIN window envelope. Every finished bill is stored with all its figures and never recalculated.

## Reading meters

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/ocr-dark.svg">
  <img src="docs/ocr-light.svg" alt="OCR on 667 real photos: 90 percent right, 3 percent wrong, 7 percent left empty.">
</picture>

[PP-OCRv6](https://huggingface.co/PaddlePaddle/PP-OCRv6_medium_rec_onnx) runs inside the service. **OCR sends no photo to an AI service.** A reading is never saved without somebody confirming it.

<details>
<summary>How this was measured</summary>

<br>

667 upright photos from the [Toloka water meter dataset](https://ieee-dataport.org/open-access/water-meter-dataset), already cropped to the digits. A simulated previous reading ruled out impossible values, as it does in real use.

| | Photos |
|---|---|
| Right m³ | 600 |
| of these, right to the last digit | 441 |
| Wrong m³ | 22 |
| Left empty | 45 |

The first reading of a meter has nothing to compare with: 77 % right, 7 % wrong, 16 % empty.

</details>

## Installation

You need a PostgreSQL database and a WebDAV folder, e.g. Nextcloud. Service and Home Assistant have to run on the same machine, because they talk through a socket. That works with Home Assistant Container and Core, not yet with Home Assistant OS.

**1. Start the service**

```yaml
services:
  utility-bill:
    image: ghcr.io/ftagsold/ha_utility_bill
    restart: unless-stopped
    environment:
      DATABASE_URL: postgres://user:password@db/utility_bill
      WEBDAV_URL: https://cloud.example.com/remote.php/dav/files/me/Utility%20bills
      WEBDAV_USERNAME: me
      WEBDAV_TOKEN: app-password
    volumes:
      - landlord-socket:/run/utility-bill/landlord
      - tenant-socket:/run/utility-bill/tenant

  homeassistant:
    # your existing settings, plus:
    volumes:
      - landlord-socket:/run/utility-bill

  # optional: a second Home Assistant for the tenants
  homeassistant-tenants:
    volumes:
      - tenant-socket:/run/utility-bill

volumes:
  landlord-socket:
  tenant-socket:
```

> [!WARNING]
> Never give the tenants' instance the landlord socket. The socket alone decides who may do what.

**2. Add the component**

In HACS, add `https://github.com/ftagsold/ha_utility_bill` as a custom repository of type *Integration*, install **Utility Billing** and restart Home Assistant. Without HACS, copy `custom_components/utility_billing` into your configuration folder.

**3. Set it up**

*Settings → Devices & services → Add integration → Utility Billing*. **Nebenkosten** appears in the sidebar, everything else happens there.

<details>
<summary>Setup with YAML instead</summary>

<br>

```yaml
utility_billing:
  role: landlord          # or tenant
  socket: /run/utility-bill/service.sock
  theme: My theme         # optional
```

</details>

## Good to know

- Interface and PDF are German.
- One rental unit.
- Heating is billed to the tenants completely, so it has to be measured for their flat alone.
- In the landlord's instance, only administrators see the panel.

## Configuration

Everything about the house is set in the panel. The service itself needs only this:

| Variable | Meaning |
|---|---|
| `DATABASE_URL` | PostgreSQL, e.g. `postgres://user@localhost/utility_bill` |
| `WEBDAV_URL` | folder for photos and PDFs |
| `WEBDAV_USERNAME`, `WEBDAV_TOKEN` | WebDAV login |
| `LANDLORD_SOCKET`, `TENANT_SOCKET` | paths of the two sockets, preset in the image |
| `OCR_MODEL` | path of the OCR model, preset in the image |

<details>
<summary><b>Development</b></summary>

<br>

Needs Rust, Node and a local PostgreSQL.

```sh
models/download.sh                              # OCR model, 77 MB
(cd panel && npm ci && npm run build)           # panel, gets embedded into the service
cargo run --example sample                      # sample bills in samples/

# tests create their own databases
DATABASE_URL=postgres://postgres@localhost/postgres cargo test
```

To try the panels without Home Assistant:

```sh
node panel/dev/server.mjs /tmp/landlord.sock /tmp/tenant.sock &

createdb utility_bill
DATABASE_URL=postgres://localhost/utility_bill \
WEBDAV_URL=http://127.0.0.1:8199/dav WEBDAV_USERNAME=x WEBDAV_TOKEN=x \
LANDLORD_SOCKET=/tmp/landlord.sock TENANT_SOCKET=/tmp/tenant.sock \
cargo run --release
```

Then open <http://127.0.0.1:8199/?role=landlord> or <http://127.0.0.1:8199/?role=tenant>, with `&dark` for dark mode.

</details>

---

<sub>All names and numbers in the pictures are invented. This is a tool, not legal advice: what may be billed depends on your rental agreement.<br>[MIT license](LICENSE). The fonts Roboto and Inter are under the SIL Open Font License.</sub>
