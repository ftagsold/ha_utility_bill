#let d = json("data.json")
#let f = d.figures
#let cmp = d.comparison
#let accent = rgb("#d9480f")
#let series = rgb("#e8590c")
#let ink = rgb("#212121")
#let muted = rgb("#727272")
#let past = rgb("#bdbdbd")
#let hair = rgb("#e0e0e0")
#let tint = rgb("#fff1e3")

// ---- formatting ----

#let dec(x) = decimal(str(x))
#let num(x, digits: 2) = {
  let v = calc.round(dec(x), digits: digits)
  let parts = str(calc.abs(v)).split(".")
  let whole = parts.at(0)
  let grouped = ""
  for (i, c) in whole.clusters().enumerate() {
    if i > 0 and calc.rem(whole.len() - i, 3) == 0 { grouped += "." }
    grouped += c
  }
  let frac = if parts.len() > 1 { parts.at(1) } else { "" }
  while frac.len() < digits { frac += "0" }
  (if v < 0 { "−" } else { "" }) + grouped + (if digits > 0 { "," + frac } else { "" })
}
#let eur(x) = num(x) + " €"
#let digits-of(unit) = if unit == "kWh" { 0 } else if unit == "€/kWh" { 4 } else { 2 }
#let val(x, unit) = num(x, digits: digits-of(unit)) + " " + unit
// units keep only the decimals they need
#let units(x) = {
  let parts = str(dec(x)).split(".")
  let frac = if parts.len() > 1 { parts.at(1).trim("0", at: end) } else { "" }
  num(x, digits: calc.min(frac.len(), 3))
}
#let date(s) = { let p = s.split("-"); p.at(2) + "." + p.at(1) + "." + p.at(0) }
#let months = ("Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember")
#let month(s) = { let p = s.split("-"); months.at(int(p.at(1)) - 1) + " " + p.at(0) }
#let arrow(x) = if dec(x) > 0 { "▲" } else if dec(x) < 0 { "▼" } else { "=" }
#let signed(x, unit) = (if dec(x) > 0 { "+" } else { "" }) + val(x, unit)
#let percent(x) = (if dec(x) > 0 { "+" } else { "" }) + num(x, digits: 1) + " %"

// ---- page ----

#set document(title: "Nebenkostenabrechnung " + d.label, author: d.landlord.name)
#set text(font: ("Roboto", "Inter"), size: 9.5pt, fill: ink, lang: "de", number-width: "tabular", hyphenate: true)
#set par(leading: 0.62em, spacing: 1em)
#set page(
  paper: "a4",
  margin: (left: 25mm, right: 20mm, top: 22mm, bottom: 24mm),
  foreground: if d.draft { rotate(-52deg, box(width: 260mm, align(center, text(120pt, weight: "bold", hyphenate: false, fill: rgb(217, 72, 15, 22))[ENTWURF]))) },
  footer: context {
    set text(7.5pt, fill: muted)
    line(length: 100%, stroke: 0.5pt + hair)
    v(-4pt)
    grid(columns: (1fr, auto),
      [Nebenkostenabrechnung #d.label · #d.landlord.name],
      [Seite #counter(page).display() von #counter(page).final().at(0)])
  },
)
#show heading.where(level: 1): it => block(below: 5mm, text(17pt, weight: "bold", it.body))
#show heading.where(level: 2): it => block(above: 8mm, below: 3.5mm, sticky: true, text(11.5pt, weight: "semibold", it.body))

#let card(body, inset: 5mm, ..args) = block(fill: tint, radius: 8pt, inset: inset, width: 100%, breakable: false, ..args, body)
#let label(body) = text(8pt, fill: muted, body)
#let dot(color) = box(width: 7pt, height: 7pt, radius: 2pt, fill: color, baseline: 0.5pt)

#let rows(columns, align, head, ..cells) = {
    set text(9pt)
  table(
    columns: columns, align: align,
    inset: (x, y) => (left: if x == 0 { 0mm } else { 4mm }, right: 0mm, y: 2.4mm),
    stroke: (x, y) => (bottom: if y == 0 { 0.9pt + ink } else { 0.5pt + hair }),
    table.header(..head.map(h => text(8pt, weight: "medium", fill: muted, h))),
    ..cells,
  )
}

// ---- page 1: letter, address in the DIN 5008 window ----

#place(top + left, dx: 0mm, dy: 23mm, box(width: 80mm, height: 45mm, {
  text(6.5pt, fill: muted, (d.landlord.name, ..d.landlord.lines).join(" · "))
  v(3mm, weak: true)
  set text(10.5pt)
  (d.tenant.name, ..d.tenant.lines).join(linebreak())
}))
#place(top + left, text(13pt, weight: "bold", fill: accent)[Nebenkostenabrechnung])
#place(top + right, dy: 23mm, {
  set align(right)
  set text(9pt)
  text(weight: "semibold", d.landlord.name)
  linebreak()
  d.landlord.lines.join(linebreak())
  v(4mm)
  label[Datum]
  linebreak()
  date(d.date)
})
#v(76mm)

#set par(leading: 0.72em, spacing: 1.5em)
#show heading.where(level: 1): set block(below: 7mm)
= Abrechnung #date(f.input.start) bis #date(f.input.end)

#d.salutation

#let owed = dec(f.balance) > 0
#let even = dec(f.balance) == 0
hiermit erhalten Sie die Abrechnung Ihrer Nebenkosten.
#if cmp != none and cmp.total.percent != none [
  Ihre Kosten sind #if calc.abs(dec(cmp.total.percent)) < decimal("0.5") [etwa gleich geblieben] else [#if cmp.per_day [pro Tag] um #num(calc.abs(dec(cmp.total.percent)), digits: 0) % #if dec(cmp.total.percent) > 0 [gestiegen] else [gesunken]].
]

#card(above: 7mm, below: 7mm, inset: 7mm)[
  #grid(columns: (1fr, auto), align: (left + horizon, right + horizon),
    [
      #text(10pt, weight: "medium", fill: muted, if even [Ausgeglichen] else if owed [Ihre Nachzahlung] else [Ihr Guthaben])
      #v(5mm, weak: true)
      #text(29pt, weight: "bold", fill: accent, eur(calc.abs(dec(f.balance))))
    ],
    grid(columns: (auto, auto), column-gutter: 8mm, row-gutter: 3mm, align: (left, right),
      label[Ihre Kosten], eur(f.total),
      label[Ihre Vorauszahlungen], eur(-dec(f.paid)),
      grid.hline(stroke: 0.6pt + past),
      grid.cell(inset: (top: 2mm), text(weight: "semibold", if owed [Nachzahlung] else if even [Ergebnis] else [Guthaben])),
      grid.cell(inset: (top: 2mm), text(weight: "semibold", eur(calc.abs(dec(f.balance))))),
    ),
  )
]

#if owed [
  Bitte überweisen Sie den Betrag bis zum *#date(d.due)* auf folgendes Konto:
  #block(inset: (left: 0mm), [#d.landlord.name · IBAN #d.landlord.iban · Verwendungszweck: Nebenkosten #d.label])
] else if not even [
  Wir überweisen Ihnen das Guthaben bis zum *#date(d.due)*.
]

#let dp = d.down_payment
#block(breakable: false, width: 100%, stroke: (left: 2.5pt + accent), above: 7mm, below: 7mm, inset: (left: 4mm, y: 1mm))[
  #text(weight: "semibold")[Ihre monatliche Vorauszahlung]
  #v(3mm, weak: true)
  #if dec(dp.old) == dec(dp.new) [
    Die Vorauszahlung bleibt unverändert bei *#eur(dp.new)*.
  ] else [
    Ab *#month(dp.from)* beträgt die Vorauszahlung *#eur(dp.new)* pro Monat. Bisher waren es #eur(dp.old), das sind #eur(calc.abs(dec(dp.new) - dec(dp.old))) #if dec(dp.new) > dec(dp.old) [mehr] else [weniger].
  ]
]

Die Belege können Sie nach Absprache einsehen.

Mit freundlichen Grüßen

#v(9mm)
#d.landlord.name

// ---- details ----

#pagebreak()
#set par(leading: 0.62em, spacing: 1em)
= Ihre Kosten im Einzelnen

#rows((1fr, auto, auto, auto, auto), (left, right, left, right, right),
  ([Kostenart], [Gesamtkosten], [Verteilt nach], [Ihr Anteil], [Ihre Kosten]),
  ..for l in f.lines {
    (text(weight: "medium", l.name), eur(l.total), l.key, [#units(l.tenant_units) von #units(l.total_units)], text(weight: "medium", eur(l.share)))
  },
  table.cell(colspan: 4, text(weight: "bold")[Summe]), text(weight: "bold", eur(f.total)),
  table.cell(colspan: 4)[Vorauszahlungen], eur(-dec(f.paid)),
  table.cell(colspan: 4, text(weight: "bold", fill: accent, if owed [Nachzahlung] else if even [Ergebnis] else [Guthaben])),
  text(weight: "bold", fill: accent, eur(calc.abs(dec(f.balance)))),
)

#text(8pt, fill: muted)[
  #let has(id) = f.lines.any(l => l.id == id)
  #if has("heating") [Heizung: Die Wärmepumpe heizt nur Ihre Wohnung, der Strom dafür wird vollständig berechnet.]
  #if has("hot_water") [Warmwasser: Der Strom für das Warmwasser des Hauses wird nach dem gemessenen Warmwasser aufgeteilt.]
  Wasser und Abwasser: Die Rechnung des Versorgers wird nach dem gemessenen Wasser (kalt und warm) aufgeteilt.
  #if f.input.at("heating_pump", default: none) != none [Der Strom der Umwälzpumpe gehört zur Heizung.]
  #if f.input.at("circulation_pump", default: none) != none [Der Strom der Zirkulationspumpe gehört zum Warmwasser.]
]

// total meters against their sub-meters: only what reaches the tenants
#let diffs = f.at("differences", default: ()).filter(x => dec(x.tenant) > 0 or x.scaled)
#if diffs.len() > 0 [
  == Differenzen zwischen Gesamt- und Einzelzählern
  #let digits(x) = if x.unit == "m³" { 3 } else { 0 }
  #let amount(x, v) = num(v, digits: digits(x)) + " " + x.unit
  #let part(x) = if dec(x.tenant_units) >= dec(x.total_units) { [voll] } else if dec(x.tenant_units) <= 0 { [keiner] } else [#units(x.tenant_units) von #units(x.total_units)]
  #rows((1fr, auto, auto, auto, auto, auto, auto), (left, right, right, right, right, right, right),
    ([Zähler], [Gesamtzähler], [Einzelzähler], [Differenz], [Ihr Anteil], [Ihre Menge], [Ihre Kosten]),
    ..for x in diffs {
      (text(weight: "medium", x.name), amount(x, x.total), amount(x, x.measured), amount(x, x.difference), part(x), amount(x, x.tenant), eur(x.tenant_cost))
    },
  )
  #text(8pt, fill: muted)[
    Ein Gesamtzähler misst auch, was kein Einzelzähler erfasst. Diese Differenz wird nach dem angegebenen Anteil verteilt.
    #if diffs.any(x => x.id == "water" and dec(x.tenant) > 0) [Beim Wasser ist sie in »Wasser und Abwasser« enthalten.]
    #if diffs.any(x => x.id == "pump" and dec(x.tenant) > 0) [Bei der Wärmepumpe ist sie die Zeile »Wärmepumpe (sonstiges)«, zum Beispiel Standby.]
    #if diffs.any(x => x.scaled) [Wo die Einzelzähler mehr zeigen als der Gesamtzähler, wurden sie anteilig auf den Gesamtzähler gekürzt.]
  ]
]

#let energies = (
  ("Heizung", f.input.heating), ("Warmwasser", f.input.hot_water), ("Haushaltsstrom", f.input.household),
  ("Umwälzpumpe (Heizung)", f.input.at("heating_pump", default: none)),
  ("Zirkulationspumpe (Warmwasser)", f.input.at("circulation_pump", default: none)),
// a switched-off meter has nothing to show
).filter(e => e.at(1) != none and not (dec(e.at(1).kwh) == 0 and dec(e.at(1).cost) == 0 and e.at(1).corrections.len() == 0))
== Strom
#rows((1fr, auto, auto, auto), (left, right, right, right),
  ([Verwendung], [Verbrauch], [Durchschnittspreis], [Kosten]),
  ..for (name, e) in energies {
    let price = if dec(e.kwh) > 0 { num(dec(e.cost) / dec(e.kwh) * 100) + " ct/kWh" } else { "–" }
    (name, val(e.kwh, "kWh"), price, eur(e.cost))
    for c in e.corrections { ([#name, Korrektur: #c.note], val(c.kwh, "kWh"), [], eur(c.cost)) }
  })

#block(breakable: false)[
== Ihre Wasserzähler
#let kinds = (cold: "Kalt", warm: "Warm")
#rows((1fr, auto, auto, auto, auto), (left, left, right, right, right),
  ([Raum], [Wasser], [Anfang], [Ende], [Verbrauch]),
  ..for m in f.input.meters.filter(m => m.party == "tenant") {
    for (i, s) in m.segments.enumerate() {
      ([#m.room#if i > 0 [ (neuer Zähler)]], kinds.at(m.water), num(s.start, digits: 3), num(s.end, digits: 3), num(dec(s.end) - dec(s.start), digits: 3) + " m³")
    }
  },
  table.cell(colspan: 4, text(weight: "semibold")[Ihr Verbrauch: Kaltwasser #num(f.tenant_water.cold, digits: 3) m³, Warmwasser #num(f.tenant_water.warm, digits: 3) m³]),
  text(weight: "semibold", num(dec(f.tenant_water.cold) + dec(f.tenant_water.warm), digits: 3) + " m³"),
  ..{
    let extra = diffs.filter(x => x.id == "water").fold(dec(0), (a, x) => a + dec(x.tenant))
    if extra > 0 {
      (table.cell(colspan: 4)[Dazu Ihr Anteil an der Differenz der Hauptwasserzähler], "+ " + num(extra, digits: 3) + " m³")
    } else { () }
  },
  table.cell(colspan: 4)[Ganzes Haus: Kaltwasser #num(f.house_water.cold, digits: 3) m³, Warmwasser #num(f.house_water.warm, digits: 3) m³],
  num(dec(f.house_water.cold) + dec(f.house_water.warm), digits: 3) + " m³",
  // with main meters they decide the house total, not the sum of the room meters
  ..{
    let mains = f.input.at("main_water", default: ())
    if mains.len() > 0 {
      (table.cell(colspan: 4)[Laut Hauptwasserzähler, so abgerechnet], num(mains.fold(dec(0), (a, m) => a + dec(m.reading)), digits: 3) + " m³")
    } else { () }
  },
)
]

// ---- statistics ----

#let legend = if cmp != none {
  set text(8pt, fill: muted)
  [#dot(past) #h(1mm) #d.previous_label #h(5mm) #dot(series) #h(1mm) #d.label]
}
#let share-of(x, top) = if top <= 0 { 0% } else { calc.max(0.0, float(x) / top) * 72% }
#let bar(x, top, unit, color, strong: false) = grid(
  columns: (share-of(x, top), auto), column-gutter: 1.5mm, align: horizon,
  rect(width: 100%, height: 3.6mm, fill: color, radius: (right: 2pt), stroke: none),
  text(8pt, weight: if strong { "semibold" } else { "regular" }, fill: if strong { ink } else { muted }, val(x, unit)),
)
#let change(c) = {
  set text(8.5pt)
  if c.status == "new" { label[neu] } else if c.status == "dropped" { label[entfallen] } else if c.percent != none {
    [#arrow(c.percent) #percent(c.percent)]
  } else if c.difference != none { [#arrow(c.difference) #signed(c.difference, c.unit)] }
}
// horizontal bars, previous above current
#let bars(items) = {
  let values = items.map(c => (c.previous, c.current)).flatten().filter(x => x != none).map(float)
  let top = calc.max(0.0, ..values)
  grid(columns: (36mm, 1fr, 24mm), row-gutter: 3.6mm, column-gutter: 3mm, align: (left + horizon, left + horizon, right + horizon),
    ..for c in items {
      (text(9pt, c.name),
       stack(spacing: 0.7mm,
         ..if c.previous != none { (bar(c.previous, top, c.unit, past),) },
         ..if c.current != none { (bar(c.current, top, c.unit, series, strong: true),) }),
       change(c))
    })
}
#let single(id, name, value, unit) = (id: id, name: name, unit: unit, previous: none, current: value, status: "single", percent: none, difference: none)

#pagebreak()
= #if cmp != none [Vergleich mit dem vorigen Zeitraum] else [Ihr Verbrauch im Überblick]

#if cmp != none and cmp.per_day [
  #label[Die Zeiträume sind verschieden lang (#cmp.previous_days und #cmp.current_days Tage). Prozentwerte vergleichen deshalb Werte pro Tag.]
]

#let cost-items = if cmp != none { cmp.costs } else { f.lines.map(l => single(l.id, l.name, l.share, "€")) }
#let usage-items = if cmp != none { cmp.usage } else {
  (
    ..energies.map(e => single(e.at(0), e.at(0), str(dec(e.at(1).kwh) + e.at(1).corrections.map(c => dec(c.kwh)).sum(default: decimal(0))), "kWh")),
    single("cold", "Kaltwasser", f.tenant_water.cold, "m³"),
    single("warm", "Warmwasser", f.tenant_water.warm, "m³"),
  )
}

#let headed(title, body) = block(breakable: false, width: 100%, above: 7mm, {
  grid(columns: (1fr, auto), align: horizon, text(11.5pt, weight: "semibold", title), legend)
  v(4mm, weak: true)
  body
})

#headed([Kosten je Kostenart], bars(cost-items))

#if cmp != none {
  block(above: 6mm, card({
    set text(9pt)
    set par(leading: 0.75em)
    grid(columns: (1fr, 1fr), column-gutter: 6mm, row-gutter: 2.6mm, ..d.sentences)
  }))
}

#headed([Strom], bars(usage-items.filter(c => c.unit == "kWh")))
#headed([Ihr Wasser], bars(usage-items.filter(c => c.unit == "m³")))

#let columns-chart(groups, height: 34mm) = {
  let top = calc.max(1.0, ..groups.map(g => g.bars.map(b => float(b.at(0)))).flatten())
  block(width: 100%, {
    set block(spacing: 1.2mm)
    grid(columns: (1fr,) * groups.len(), column-gutter: 2.5mm, align: center + bottom,
      ..groups.map(g => box(height: height, width: 100%, align(bottom, grid(columns: (1fr,) * g.bars.len(), column-gutter: 0.6mm, align: bottom + center,
        ..g.bars.map(b => stack(spacing: 1mm,
          if b.at(2) { text(6.5pt, fill: muted, num(b.at(0), digits: 0)) },
          rect(width: 100%, height: float(b.at(0)) / top * (height - 4mm), fill: b.at(1), radius: (top: 1.5pt), stroke: none))))))))
    line(length: 100%, stroke: 0.6pt + past)
    grid(columns: (1fr,) * groups.len(), column-gutter: 2.5mm, align: center, ..groups.map(g => text(7.5pt, fill: muted, g.name)))
  })
}

#if d.months.len() > 1 {
  headed([Strom für die Heizung pro Monat (kWh)], columns-chart(d.months.map(m => (
    name: m.name,
    bars: (
      ..if cmp != none { ((if m.previous == none { "0" } else { m.previous }, past, false),) },
      (if m.current == none { "0" } else { m.current }, series, true),
    ),
  ))))
}

#if cmp != none {
  heading(level: 2)[Kosten im Vergleich]
  let head = ([], d.previous_label, d.label, [Änderung], if cmp.per_day [in % pro Tag] else [in %])
  let cell(x, unit) = if x == none { "–" } else { val(x, unit) }
  let row(c, weight: "regular") = (
    text(weight: weight, c.name), cell(c.previous, c.unit), text(weight: weight, cell(c.current, c.unit)),
    if c.difference != none { signed(c.difference, c.unit) } else { [] },
    if c.status == "new" { [neu] } else if c.status == "dropped" { [entfallen] } else if c.percent != none { [#arrow(c.percent) #percent(c.percent)] } else { [–] },
  )
  rows((1fr, auto, auto, auto, auto), (left, right, right, right, right),
    head,
    ..for c in cmp.costs { row(c) },
    ..row(cmp.total, weight: "semibold"),
    ..row(cmp.paid),
    ..row(cmp.balance, weight: "semibold"),
  )
  label[Ergebnis: Ein positiver Wert ist eine Nachzahlung, ein negativer ein Guthaben.]
  heading(level: 2)[Verbrauch im Vergleich]
  rows((1fr, auto, auto, auto, auto), (left, right, right, right, right), head,
    ..for c in cmp.usage { row(c) },
  )
}
