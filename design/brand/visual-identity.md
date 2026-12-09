---
style: ste
summary: >
  The srs logotype and its rules (lowercase, sans serif, heaviest weight,
  italic, one gray), what each choice means, the brand colours, the typefaces
  and palette of the PDFs, the title page, and the name in running text.
links: [documentation]
---

# Visual identity

Status: **Implemented** on the title page of this book, and in the palette of
`design/index.typ`.

## The logotype

The title page of this book shows the logotype in its two forms: gray on the
dark background, and gray on the light background. When srs is a brand, on a
title page, a logo, an icon or a banner, it is set:

- in **lowercase**: `srs`, never `SRS` or `Srs`;
- in a **sans serif**, at its **heaviest weight** (black, 900);
- in **italic**;
- in one **gray**, for all three letters.

The typeface is Inter Display Black Italic. Inter, DM Sans and Fira Sans are
the fallbacks (`design/index.typ`).

## What each choice says

- **Thickness** is stability and robustness.
- **Italics** are speed and performance.
- **Sans serif** is modern, unobtrusive and unadorned.
- **Lowercase** is simplicity and ease of use.
- **Gray** is a background colour that goes with anything. SRS serves stably
  and reliably in the background.

## Colours

| **Use** | **Colour** | **Notes** |
| --- | --- | --- |
| Dark background | `#111111` | The title page. |
| Logotype on dark | `#a6a6a6` | 7.7:1 on `#111111`: WCAG AAA at any size. |
| Small text on dark | `#a6a6a6` | The quiet line below the logotype. |
| Other text on dark | `#ece6d8` | Warm off-white, for the name above the logotype. |
| Logotype on light | `#767676` | 4.5:1 on white: AA at any size. `#a6a6a6` is too faint on a light background (2.4:1). |

On the light page of the PDF (`#f1f1f1`), the logotype is `#6b6b6b`: 4.7:1,
AA at any size. `#767676` is 4.0:1 on that page, which is too faint.

## Typefaces

| **Use** | **Typeface** |
| --- | --- |
| Logotype | Inter Display Black Italic |
| Contents, part labels, breadcrumbs and headings | Schibsted Grotesk |
| Body text | Atkinson Hyperlegible Next |
| Code | JetBrains Mono, or DejaVu Sans Mono |

Atkinson Hyperlegible Next is a sans serif for clear reading. Its capital I
has a head and a foot, so it does not look like a lowercase l or the digit 1.
Schibsted Grotesk is a sans serif with a strong shape for short lines.

`design/fonts` holds Schibsted Grotesk and Atkinson Hyperlegible Next as TTF
files, with their SIL Open Font Licenses. `scripts/compile-pdf.sh` always
gives Typst this folder, so the PDF is the same on every machine.

## The PDF palette

The PDF has a light mode and a dark mode. `design/index.typ` uses these
colours. Text colours have a contrast of 4.5:1 or more on the page and on the
code background.

The accent is a muted, desaturated forest green. Links use it, and so do the
lines and borders of diagrams. It has a contrast of 4.5:1 or more on the page.
Against the body text, it has 3:1 or more, so a reader can see a link without
an underline.

| **Use** | **Light** | **Dark** |
| --- | --- | --- |
| Page | `#f1f1f1` | `#111111` |
| Text | `#1c1814` | `#ece6d8` |
| Quiet text | `#5f5a55` | `#a6a6a6` |
| Logotype | `#6b6b6b` | `#a6a6a6` |
| Links (the accent) | `#4a7259` | `#658a72` |
| Code background | `#e9e4da` | `#1f1d1a` |
| Rules and table lines | `#cfcac2` | `#3a3733` |
| Code keywords | `#6e3589` | `#c792ea` |
| Code strings | `#1f6b24` | `#a5d6a7` |
| Code numbers | `#8a4f00` | `#ffcc80` |
| Code comments | `#575d66` | `#9aa0a6` |

## The title page

The logotype stands alone in the lower left, between two small lines:

- above it, the name: *Standard Resource Server*;
- below it, what the document is. Here, the line is *Design: goals, rules,
  protocol and roadmap*.

The word "design", or any other document name, never sits beside the
logotype as part of it.

## In running text

These rules are for branding only. In writing, the project name follows the
style of the text around it: SRS, or Standard Resource Server. This rule
applies to this book, code comments, the README and messages. Heavy gray
italics inside a sentence distract the reader, and no other name looks like
that.
