// Builds the design as one PDF: scripts/compile-pdf.sh
// The chapter order comes from index.md, so this file does not change when
// chapters are added. The script passes mode=dark for the dark build and
// cover=yes when design/cover_image.png exists.
#import "@preview/cmarker:0.1.10"
#import "@preview/mmdr:0.2.2": mermaid-svg

// Body text, and the face of the contents, part labels, breadcrumbs and headings
// (brand/visual-identity.md). Both are in design/fonts.
#let sans = ("Atkinson Hyperlegible Next", "Inter", "Noto Sans", "Source Sans 3", "IBM Plex Sans", "DejaVu Sans", "Liberation Sans", "Arial")
#let display = ("Schibsted Grotesk", "Inter", "Noto Sans", "DejaVu Sans", "Arial")
#let mono = ("JetBrains Mono", "DejaVu Sans Mono")

// The build script chooses the mode. Direct compilation stays light.
#let dark = sys.inputs.at("mode", default: "light") == "dark"
#let cover = sys.inputs.at("cover", default: "") == "yes"
#let part-image = sys.inputs.at("part-image", default: "") == "yes"
// The colours are the palette in brand/visual-identity.md.
#let ink = if dark { rgb("#ece6d8") } else { rgb("#1c1814") }
#let part-title-ink = if dark { ink } else { ink.transparentize(25%) }
#let muted = if dark { rgb("#a6a6a6") } else { rgb("#5f5a55") }
#let stroke-colour = if dark { rgb("#3a3733") } else { rgb("#cfcac2") }
#let code-fill = if dark { rgb("#1f1d1a") } else { rgb("#e9e4da") }
#let link-colour = if dark { rgb("#e8a48f") } else { rgb("#7a2e1d") }
#let page-fill = if dark { rgb("#111111") } else { rgb("#f1f1f1") }
#let logo-colour = if dark { rgb("#a6a6a6") } else { rgb("#6b6b6b") }
#let part-fade = if dark { 5% } else { 10% }
#let keyword-colour = if dark { rgb("#c792ea") } else { rgb("#6e3589") }
#let string-colour = if dark { rgb("#a5d6a7") } else { rgb("#1f6b24") }
#let number-colour = if dark { rgb("#ffcc80") } else { rgb("#8a4f00") }
#let comment-colour = if dark { rgb("#9aa0a6") } else { rgb("#575d66") }
// The logotype: lowercase, sans serif, heaviest weight, italic, one gray.
#let brand-font = ("Inter Display", "Inter", "DM Sans", "Fira Sans")

// A theme in tmTheme form gives raw blocks readable colours in both modes.
#let code-theme = bytes(
  "<?xml version='1.0' encoding='UTF-8'?>" +
  "<plist version='1.0'><dict><key>settings</key><array>" +
  "<dict><key>settings</key><dict><key>foreground</key><string>" + ink.to-hex() + "</string></dict></dict>" +
  "<dict><key>scope</key><string>comment</string><key>settings</key><dict><key>foreground</key><string>" + comment-colour.to-hex() + "</string></dict></dict>" +
  "<dict><key>scope</key><string>string,quoted</string><key>settings</key><dict><key>foreground</key><string>" + string-colour.to-hex() + "</string></dict></dict>" +
  "<dict><key>scope</key><string>constant.numeric</string><key>settings</key><dict><key>foreground</key><string>" + number-colour.to-hex() + "</string></dict></dict>" +
  "<dict><key>scope</key><string>keyword,storage.type,storage.modifier</string><key>settings</key><dict><key>foreground</key><string>" + keyword-colour.to-hex() + "</string></dict></dict>" +
  "</array></dict></plist>"
)

// Remove a leading YAML frontmatter block.
#let strip-frontmatter(s) = {
  if s.starts-with("---\n") or s.starts-with("---\r\n") {
    let parts = s.split(regex("\r?\n---\r?\n"))
    parts.slice(1).join("\n---\n")
  } else { s }
}

// Normalise a relative path such as vision/../delivery/phases.md.
#let normalise(p) = {
  let out = ()
  for s in p.split("/") {
    if s == "" or s == "." { continue }
    if s == ".." { if out.len() > 0 { let _ = out.pop() } } else { out.push(s) }
  }
  out.join("/")
}

#let dir-of(p) = {
  let i = p.split("/")
  if i.len() < 2 { "" } else { i.slice(0, i.len() - 1).join("/") }
}

// Read index.md: the title, then the files in reading order. A part starts
// at each new part folder; its name is the folder name.
#let index-src = strip-frontmatter(read("index.md"))
#let title = {
  let m = index-src.match(regex("(?m)^# +(.+?)\\s*$"))
  if m == none { "Design" } else { m.captures.at(0) }
}
#let part-name(dir) = {
  let w = dir.replace("-", " ")
  upper(w.first()) + w.slice(1)
}
#let parts = {
  let out = ()
  for line in index-src.split("\n") {
    let c = line.match(regex("^\\s*(?:[-*+]|\\d+[.)])\\s+(?:\\[.+?\\]\\((.+?\\.md)\\)|(\\S+\\.md))\\s*$"))
    if c == none { continue }
    let p = normalise(if c.captures.at(0) != none { c.captures.at(0) } else { c.captures.at(1) })
    let dir = dir-of(p)
    if out.len() == 0 or out.last().dir != dir {
      out.push((dir: dir, name: if dir == "" { none } else { part-name(dir) }, chapters: ()))
    }
    let last = out.pop()
    last.chapters.push(p)
    out.push(last)
  }
  out
}

// The breadcrumb names the design, the current part and the current chapter in lowercase.
#let breadcrumb-part = state("breadcrumb-part", "")
#let breadcrumb-chapter = state("breadcrumb-chapter", "")
#let chapter-style = state("chapter-style", "")
#let chapter-title(path) = {
  let m = read(path).match(regex("(?m)^# +(.+?)\\s*$"))
  if m == none { path } else { m.captures.at(0) }
}

// Links to other chapters become links inside the PDF; web links stay.
#let chapter-link(dir) = (dest, ..args) => {
  let body = args.pos().at(0, default: none)
  if type(dest) == str and not dest.contains("://") and not dest.starts-with("mailto:") and not dest.starts-with("#") {
    let (file, ..anchor) = dest.split("#")
    let target = if file == "" { none } else { normalise(if dir == "" { file } else { dir + "/" + file }) }
    let name = if anchor.len() > 0 { target + ":" + anchor.at(0) } else { target }
    context {
      if target != none and query(label(name)).len() > 0 { link(label(name), body) } else { body }
    }
  } else {
    link(dest, ..args)
  }
}

// An image named <name>-light.<ext> has a dark twin, <name>-dark.<ext>, which
// the dark build uses instead.
#let chapter-image(dir) = (src, ..args) => {
  let src = if dark { src.replace(regex("-light\\.(svg|png)$"), m => "-dark." + m.captures.at(0)) } else { src }
  let p = if src.starts-with("/") { src } else { normalise(if dir == "" { src } else { dir + "/" + src }) }
  image(p, ..args)
}

#set document(title: title)
#set text(font: sans, size: 10.5pt, lang: "en", fill: ink)
#show raw: set text(font: mono, size: 9pt)
#set raw(theme: code-theme)
#set par(justify: false, leading: 0.8em, spacing: 1em)
// Parts carry a "Part I - Name" label; chapters and sections have no numbers.
#set heading(numbering: none)
#show heading: set text(font: display, weight: "semibold")
#show heading.where(level: 1): it => {
  let pieces = it.body.text.split(" · ")
  text(30pt, font: display, weight: "bold", fill: part-title-ink, lower(pieces.at(pieces.len() - 1)))
}
#show heading.where(level: 2): it => context {
  v(1.4em)
  let label = chapter-style.get()
  box[
    #text(16pt, weight: "semibold", it.body)
    #if label != "" {
      h(0.5em)
      text(9pt, fill: muted)[(#label)]
    }
  ]
  v(0.7em)
}
#show heading.where(level: 3): it => { v(1em); text(12pt, it); v(0.45em) }
#show heading.where(level: 4): it => { v(0.8em); text(10.5pt, weight: "semibold", it); v(0.35em) }
// A tight list uses paragraph leading between items, so wrapped lines and
// following items have the same gap.
#set list(indent: 1.2em, body-indent: 0.6em, spacing: auto)
#set enum(indent: 1.2em, body-indent: 0.6em, spacing: auto)
#show table: set text(size: 9.5pt)
#set table(stroke: 0.5pt + stroke-colour, inset: 8pt)
#show table.cell.where(y: 0): set text(weight: "semibold")
#show link: set text(fill: link-colour)
// Mermaid fences become diagrams; other code keeps a grey block.
// Keep the page palette, but let node and line accents carry colour in both modes.
#let diagram-fill(c) = if dark { c.darken(70%) } else { c.lighten(85%) }
#let diagram-theme = (
  background: page-fill.to-hex(),
  primary_color: diagram-fill(string-colour).to-hex(),
  primary_text_color: ink.to-hex(),
  primary_border_color: string-colour.to-hex(),
  line_color: link-colour.to-hex(),
  secondary_color: diagram-fill(number-colour).to-hex(),
  tertiary_color: diagram-fill(link-colour).to-hex(),
  edge_label_background: page-fill.to-hex(),
  cluster_background: diagram-fill(link-colour).to-hex(),
  cluster_border: link-colour.to-hex(),
  sequence_actor_fill: diagram-fill(link-colour).to-hex(),
  sequence_actor_border: link-colour.to-hex(),
  sequence_actor_line: link-colour.to-hex(),
  sequence_note_fill: diagram-fill(string-colour).to-hex(),
  sequence_note_border: string-colour.to-hex(),
  sequence_activation_fill: diagram-fill(number-colour).to-hex(),
  sequence_activation_border: number-colour.to-hex(),
  text_color: ink.to-hex(),
)
#let diagram(code) = image(bytes(mermaid-svg(code, theme: diagram-theme)), format: "svg", width: 100%)
#show raw.where(block: true): it => {
  if it.lang == "mermaid" {
    diagram(it.text)
  } else {
    block(fill: code-fill, inset: 10pt, radius: 3pt, width: 100%, spacing: 1em, it)
  }
}

// Title page: the cover image fills the page width behind the title.
#page(margin: 0cm, fill: page-fill, numbering: none)[
  #if cover [
    #place(top + center, image("./cover_image.png", width: 100%, height: auto))
  ]
  #place(bottom + left, dx: 2.3cm, dy: -2.5cm)[
    #set text(top-edge: "cap-height", bottom-edge: "baseline")
    #stack(spacing: 14pt,
      text(12pt, weight: "semibold", fill: ink)[Standard Resource Server],
      text(font: brand-font, weight: 900, style: "italic", size: 96pt, tracking: -0.03em,
        top-edge: "x-height", fill: logo-colour, lower(title)),
      text(12pt, fill: muted)[Design: goals, rules, protocol and roadmap],
    )
  ]
]

#set page(paper: "a4", margin: (x: 2.3cm, y: 2.5cm), fill: page-fill, numbering: "1",
  footer: context [#text(8.5pt, font: display, fill: muted)[
    #lower(title)
    #if breadcrumb-part.get() != "" [#h(0.4em) · #h(0.4em) #lower(breadcrumb-part.get())]
    #h(0.4em) · #h(0.4em) #lower(breadcrumb-chapter.get())
    #h(1fr) #counter(page).display()
  ]])

#show outline: set text(font: display)
#show outline.entry.where(level: 1): it => {
  show link: set text(fill: ink)
  set text(weight: "bold")
  link(it.element.location(), it.inner())
}
#show outline.entry.where(level: 2): it => {
  show link: set text(fill: ink)
  it
}

#breadcrumb-chapter.update("Contents")
#text(20pt, font: display, weight: "semibold")[Contents]
#v(0.8em)
#outline(title: none, depth: 2, indent: auto)

#for (part-index, part) in parts.enumerate() {
  if part.name == none { breadcrumb-part.update("") }
  if part.name != none {
    let label = "Part " + numbering("I", part-index + 1) + " · " + part.name
    page(
      numbering: none,
      footer: none,
      background: if part-image [
        #box(width: 100%, height: 100%)[
          #image("./part_image.png", width: 100%, height: 100%, fit: "cover")
          #place(top + left)[#rect(width: 100%, height: 100%, fill: page-fill.transparentize(part-fade))]
        ]
      ],
    )[
      #breadcrumb-part.update(part.name)
      #align(center + horizon)[#heading(level: 1, numbering: none, label)]
    ]
  }
  for (chapter-index, path) in part.chapters.enumerate() {
    if chapter-index > 0 { pagebreak() }
    let dir = dir-of(path)
    breadcrumb-chapter.update(chapter-title(path))
    let (meta, body) = cmarker.render-with-metadata(
      read(path),
      metadata-block: "frontmatter-yaml",
      h1-level: if dir == "" { 1 } else { 2 },
      label-prefix: path + ":",
      scope: (link: chapter-link(dir), image: chapter-image(dir)),
    )
    chapter-style.update(if "style" in meta { str(meta.style) } else { "" })
    [#metadata(path)#label(path)]
    body
  }
}