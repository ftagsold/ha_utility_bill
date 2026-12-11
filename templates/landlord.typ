// Landlord overview: what the house costs, who carries what, how the years went and what was used.
#let d = json("data.json")
#let f = d.figures
#let prev = d.previous
#let accent = rgb("#d9480f")
#let series = rgb("#e8590c")
#let own-color = rgb("#495057")
#let ink = rgb("#212121")
#let muted = rgb("#727272")
#let past = rgb("#bdbdbd")
#let hair = rgb("#e0e0e0")
#let tint = rgb("#fff1e3")
#let zebra = rgb("#f7f7f7")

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
#let kwh(x) = num(x, digits: 0) + " kWh"
#let m3(x) = num(x, digits: 1) + " m³"
#let date(s) = { let p = s.split("-"); p.at(2) + "." + p.at(1) + "." + p.at(0) }
#let arrow(x) = if dec(x) > 0 { "▲" } else if dec(x) < 0 { "▼" } else { "=" }
#let signed(x) = (if dec(x) > 0 { "+" } else { "" }) + eur(x)
#let sum(items, key) = items.fold(dec(0), (a, l) => a + dec(l.at(key)))

// landlord part of a line = house total minus the tenant's share
#let own(line) = dec(line.total) - dec(line.share)
#let prev-line(id) = if prev == none { none } else {
  let m = prev.lines.filter(l => l.id == id)
  if m.len() > 0 { m.at(0) } else { none }
}
#let prev-own(id) = { let l = prev-line(id); if l == none { none } else { own(l) } }

#set document(title: "Eigene Übersicht " + d.label)
#set text(font: "Roboto", size: 10pt, fill: ink, lang: "de")
#set page(margin: (x: 1.8cm, y: 1.8cm), footer: context {
  set text(7.5pt, fill: muted)
  [Eigene Übersicht #d.label #h(1fr) Seite #counter(page).display() von #counter(page).final().first()]
})

#let card(body, inset: 4mm) = block(fill: tint, radius: 6pt, inset: inset, width: 100%, breakable: false, body)
#let dot(color) = box(width: 7pt, height: 7pt, radius: 2pt, fill: color, baseline: 0.5pt)
#let small(body) = text(8pt, fill: muted, body)
#let headed(title, legend: none, body) = block(breakable: false, width: 100%, above: 8mm, {
  grid(columns: (1fr, auto), align: horizon, text(11.5pt, weight: "semibold", title), if legend != none { small(legend) })
  v(3.5mm, weak: true)
  body
})

// ---- header ----

#grid(columns: (1fr, auto), align: (left + bottom, right + bottom),
  stack(spacing: 2mm, text(18pt, weight: "bold")[Eigene Übersicht], text(fill: muted)[Zeitraum #d.label]),
  align(right, small[#d.landlord.name \ Erstellt am #date(d.date)]),
)
#v(2mm)
#line(length: 100%, stroke: 0.5pt + hair)
#small[Nur für Sie. Keine Abrechnung für die Mieter.]

// ---- key figures ----

#let house = sum(f.lines, "total")
#let tenant = sum(f.lines, "share")
#let mine = house - tenant
#let prev-mine = if prev == none { none } else { sum(prev.lines, "total") - sum(prev.lines, "share") }
#let tile(title, value, note: none, strong: false) = block(fill: if strong { tint } else { zebra }, radius: 6pt, inset: 3.5mm, width: 100%, height: 19mm, {
  small(title)
  v(1.5mm, weak: true)
  text(14pt, weight: "semibold", fill: if strong { accent } else { ink }, value)
  if note != none { v(1mm, weak: true); small(note) }
})
#let balance = dec(f.balance)
#v(5mm)
#grid(columns: (1fr, 1fr, 1fr), gutter: 3mm,
  tile([Haus gesamt], eur(house)),
  tile([Tragen die Mieter], eur(tenant), note: if house > 0 [#num(tenant / house * 100, digits: 0) % der Kosten]),
  tile([Ihr Anteil], eur(mine), strong: true, note: if prev-mine != none [#arrow(mine - prev-mine) #signed(mine - prev-mine) ggü. #d.previous_label]),
  tile([Vorauszahlungen erhalten], eur(f.paid)),
  tile(if balance > 0 [Nachzahlung der Mieter] else if balance < 0 [Guthaben der Mieter] else [Ergebnis], eur(calc.abs(balance))),
  tile([Ihr Anteil pro Monat], eur(mine / 12)),
)

// ---- who carries what ----

#let top = calc.max(1.0, ..f.lines.map(l => float(l.total)))
#let split-bar(l) = {
  let width = float(l.total) / top * 100%
  let t = if float(l.total) > 0 { float(l.share) / float(l.total) } else { 0 }
  box(width: width, height: 4mm, clip: true, radius: 2pt, grid(columns: (t * 100%, 1fr),
    rect(width: 100%, height: 4mm, fill: series, stroke: none),
    rect(width: 100%, height: 4mm, fill: own-color, stroke: none)))
}
#headed([Wer trägt was], legend: [#dot(series) Mieter #h(4mm) #dot(own-color) Sie], grid(
  columns: (38mm, 1fr, 22mm), row-gutter: 3mm, column-gutter: 3mm, align: (left + horizon, left + horizon, right + horizon),
  ..f.lines.map(l => (text(9pt, l.name), split-bar(l), text(8.5pt, eur(l.total)))).flatten()
))

// ---- table ----

#let head(s) = text(fill: muted, size: 8.5pt, weight: "medium")[#s]
#headed([Kosten im Einzelnen], table(
  columns: (1fr, auto, auto, auto, auto),
  stroke: none,
  fill: (_, y) => if y > 0 and calc.odd(y) { zebra },
  align: (left, right, right, right, right),
  inset: (x: 5pt, y: 5pt),
  table.header(head[Kostenart], head[Haus gesamt], head[Mieter], head[Ihr Anteil], head[ggü. #if prev != none [#d.previous_label] else [Vorjahr]]),
  ..f.lines.map(l => (
    [#l.name],
    [#eur(l.total)],
    [#eur(l.share)],
    [#eur(own(l))],
    {
      let p = prev-own(l.id)
      if p == none { text(fill: muted)[—] } else { text(fill: muted)[#arrow(own(l) - p) #signed(own(l) - p)] }
    },
  )).flatten(),
  table.hline(stroke: 0.5pt + hair),
  text(weight: "bold")[Summe], text(weight: "bold", eur(house)), text(weight: "bold", eur(tenant)), text(weight: "bold", fill: accent, eur(mine)),
  if prev-mine == none { [] } else { text(fill: muted)[#arrow(mine - prev-mine) #signed(mine - prev-mine)] },
))

// ---- charts ----

// groups of columns, each bar (value, color, labelled)
#let columns-chart(groups, height: 36mm) = {
  let top = calc.max(1.0, ..groups.map(g => g.bars.map(b => float(b.at(0)))).flatten())
  block(width: 100%, {
    set block(spacing: 1.2mm)
    grid(columns: (1fr,) * groups.len(), column-gutter: 2.5mm, align: center + bottom,
      ..groups.map(g => box(height: height, width: 100%, align(bottom, grid(columns: (1fr,) * g.bars.len(), column-gutter: 0.6mm, align: bottom + center,
        ..g.bars.map(b => stack(spacing: 1mm,
          if b.at(2) { text(6pt, fill: muted, num(b.at(0), digits: 0)) },
          rect(width: 100%, height: float(b.at(0)) / top * (height - 4mm), fill: b.at(1), radius: (top: 1.5pt), stroke: none))))))))
    line(length: 100%, stroke: 0.6pt + past)
    grid(columns: (1fr,) * groups.len(), column-gutter: 2.5mm, align: center, ..groups.map(g => text(7pt, fill: muted, g.name)))
  })
}

// horizontal bars, previous above current
#let bars(items, unit) = {
  let top = calc.max(1.0, ..items.map(i => (i.previous, i.current)).flatten().filter(x => x != none).map(float))
  let bar(x, color, strong) = grid(columns: (calc.max(0.0, float(x) / top) * 70%, auto), column-gutter: 1.5mm, align: horizon,
    rect(width: 100%, height: 3.4mm, fill: color, radius: (right: 2pt), stroke: none),
    text(8pt, weight: if strong { "semibold" } else { "regular" }, fill: if strong { ink } else { muted }, unit(x)))
  grid(columns: (38mm, 1fr), row-gutter: 3.2mm, column-gutter: 3mm, align: (left + horizon, left + horizon),
    ..for i in items {
      (text(9pt, i.name), stack(spacing: 0.7mm,
        ..if i.previous != none { (bar(i.previous, past, false),) },
        bar(i.current, series, true)))
    })
}

#if d.history.len() > 1 {
  headed([Die Jahre im Vergleich], legend: [#dot(past) Haus gesamt #h(4mm) #dot(series) Mieter #h(4mm) #dot(own-color) Sie],
    columns-chart(d.history.map(y => (
      name: y.label,
      bars: ((y.total, past, false), (y.tenant, series, false), (dec(y.total) - dec(y.tenant), own-color, true)),
    ))))
}

#let total-kwh(e) = if e == none { none } else { dec(e.kwh) + e.corrections.fold(dec(0), (a, c) => a + dec(c.kwh)) }
#let energy(name, key, from: f.input) = {
  let current = total-kwh(from.at(key, default: none))
  if current == none { () } else {
    let p = if prev == none { none } else { total-kwh(prev.input.at(key, default: none)) }
    ((name: name, previous: p, current: current),)
  }
}
#let energies = (
  ..energy("Wärmepumpe gesamt", "pump"),
  ..energy("Heizung", "heating"),
  ..energy("Warmwasser", "hot_water"),
  ..energy("Umwälzpumpe", "heating_pump"),
  ..energy("Zirkulationspumpe", "circulation_pump"),
  ..energy("Haushaltsstrom Mieter", "household"),
  ..if d.own_kwh != none { ((name: "Eigener Haushaltsstrom", previous: none, current: d.own_kwh),) },
)
#headed([Strom], legend: if prev != none [#dot(past) #d.previous_label #h(4mm) #dot(series) #d.label], bars(energies, kwh))

#if d.months.len() > 1 {
  headed([Strom für die Heizung pro Monat (kWh)], legend: if prev != none [#dot(past) #d.previous_label #h(4mm) #dot(series) #d.label],
    columns-chart(d.months.map(m => (
      name: m.name,
      bars: (
        ..if prev != none { ((if m.previous == none { "0" } else { m.previous }, past, false),) },
        (if m.current == none { "0" } else { m.current }, series, true),
      ),
    ))))
}

// ---- water ----

#let water(kind) = {
  let h = dec(f.house_water.at(kind))
  let t = dec(f.tenant_water.at(kind))
  (h, t, h - t)
}
#headed([Wasser], legend: [#dot(series) Mieter #h(4mm) #dot(own-color) Sie], {
  let rows = (("Kaltwasser", water("cold")), ("Warmwasser", water("warm")))
  let top = calc.max(1.0, ..rows.map(r => float(r.at(1).at(0))))
  grid(columns: (38mm, 1fr, 40mm), row-gutter: 3.2mm, column-gutter: 3mm, align: (left + horizon, left + horizon, right + horizon),
    ..for (name, (total, t, _)) in rows {
      let share = if total > 0 { float(t) / float(total) } else { 0 }
      (text(9pt, name),
       box(width: float(total) / top * 100%, height: 4mm, clip: true, radius: 2pt, grid(columns: (share * 100%, 1fr),
         rect(width: 100%, height: 4mm, fill: series, stroke: none), rect(width: 100%, height: 4mm, fill: own-color, stroke: none))),
       text(8.5pt)[#m3(total) #h(1mm) #small[(Mieter #m3(t))]])
    })
})
