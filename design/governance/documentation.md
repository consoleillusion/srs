---
style: ears
summary: >
  How design/ is organised into parts and chapters, how chapters are written,
  and which writing standards maid validates. Defines the frontmatter, write
  rules and style registry that every chapter must follow.
links: [content-style]
---

# Developer documentation

Status: **Implemented**: `scripts/check-design.ts` checks these rules, and
`scripts/compile-pdf.sh` builds the PDFs from `design/index.typ`.

This chapter defines the design book format and the writing styles that maid validates.

## Structure

`design/` contains parts. A part is a folder. A part contains chapters. A chapter is one Markdown file. A chapter contains sections. A section is a level-2 or level-3 heading and its content.

```text
design/
  index.md                  design title and the files in reading order
  index.typ                 builds the light and dark PDFs from index.md
  cover_image.png           optional image on the title page
  vision/
    <chapter-name>.md
  requirements/
    <chapter-name>.md
  architecture/
    <chapter-name>.md
  security/
    <chapter-name>.md
  engineering/
    <chapter-name>.md
  delivery/
    <chapter-name>.md
  operations/
    <chapter-name>.md
  brand/
    <chapter-name>.md
  governance/
    <chapter-name>.md
```

Part and chapter names are lowercase words joined by hyphens. They do not contain position numbers. The order of the parts and chapters is the order in `index.md`.

`index.md` holds only information that no other file holds: the design title and the reading order. It has no frontmatter. Styles, summaries and links stay in the frontmatter of each file. Chapter names come from file names and titles from level-1 headings. The part comes from the folder name.

Each project chooses its own parts.

A chapter covers one area of the project. A chapter can be 1 to 20 pages. An agent normally reads sections, not whole chapters.

## Requirements

### Chapter location
The design store shall contain each chapter as exactly one Markdown file at `design/<part>/<chapter>.md`, where the part and chapter names are lowercase, hyphenated and do not start with a digit.

### Frontmatter
Each chapter shall start with YAML frontmatter that contains the fields `style`, `summary` and `links`.

### Chapter identity
The name of a chapter shall come from its file name, and its title shall come from its level-1 heading.

### Part identity
The part of a chapter shall come from the name of its folder.

### Summary length
The `summary` field shall contain at most 60 words.

### Declared style
Each chapter shall declare exactly one style in the `style` field, and the value shall match a style in the style registry.

### Embedded styles
Where a chapter contains a fenced code block with a language tag that is a registered style, maid shall validate that block against that style instead of the chapter style.

### Addressable sections
The design store shall make each level-2 and level-3 heading addressable as `<chapter>#<heading slug>`.

### Write rule
maid shall accept a direct write to a chapter from any agent.

### Version check
When maid receives a write to a section, maid shall reject the write if the section changed after the version that the writer read.

### Unknown information
If a writer does not have the information for a required section, then the writer shall ask the user.

### Record the answer
When the answer arrives, the writer shall record it in that section. maid shall not create a separate register of questions.

### Reading order
The file `design/index.md` shall contain only the design title as a level-1 heading and a bulleted list of file paths, relative to `design/`, in reading order.

### Links
Each entry in the `links` field shall resolve to an existing chapter or section.

### Complete index
maid shall report an error for each chapter in a part folder that `design/index.md` does not list, and for each entry in `design/index.md` whose file does not exist.

### New chapters in the index
When an agent creates a chapter, maid shall add the path of the chapter to `design/index.md` after the last path in the same part folder, or at the end of the list when no path is in that folder.

### PDF build
The PDF build script shall create one light-mode PDF and one dark-mode PDF from the design with Typst.

### Single build script
The repository PDF build script shall run the PDF build script that maid installs.

### One copy of build logic
The PDF build logic shall exist in exactly one shell script.

### PDF contents
The file `design/index.typ` shall read the title and the reading order from `design/index.md`, start a part at each new part folder, label each part `Part <roman> · <name>`, give each part a page that contains only that label, show part entries in bold in the contents, include each chapter with the cmarker package, use a sans-serif font, and start with a title page that shows the title at the bottom left.

### Part title page
The part title page shall show the lowercased part folder name in bold 30pt text.

### Part contents links
When a user selects a part entry in the contents, the PDF shall open that part title page.

### Contents colours
When the contents shows a title, the PDF shall use the text colour and not a link colour.

### Part title transparency
When the PDF is in light mode, the part title text shall have 25% transparency. When the PDF is in dark mode, the part title text shall be opaque.

### Part number on the title page
The part title page shall not show a part number. The contents shall still name the part with its roman numeral.

### Part background
When `design/part_image.png` exists, each part title page shall use it as a full-page background at 5% opacity in dark mode and 10% opacity in light mode. When the file does not exist, the part title page shall use the page colour alone.

### Branding
The PDF shall use the palette in `brand/visual-identity.md`. The design title shall be lowercase.

### Syntax highlighting
The PDF shall colour keywords, strings, numbers and comments in code blocks. The colours shall be readable on both the light page background and the dark page background.

### Cover image
When `design/cover_image.png` exists, the title page shall show that image centred at full page width behind the title; otherwise the title page shall leave the cover area blank.

### Cover image overflow
When the cover image is taller than the page, the title page shall clip the bottom of the image at the page edge.

### Release asset
When a release is published with a tag of the form `v<major>.<minor>.0`, the release workflow shall attach the dark-mode PDF to that release.

### Patch releases
When a release tag has a patch number other than zero, the release workflow shall not attach a PDF.

### Installed PDF assets
maid shall install the PDF template, the PDF build script, the release workflow and the generated-artefact attributes in every project that it installs.

### Generated PDFs
The file `.gitattributes` shall mark `*.pdf` as a generated artefact.

### Page breadcrumb
Each page of the PDF shall show a footer breadcrumb in the form `<design title> · <part name> · <chapter title>`.

### Breadcrumb sources
The breadcrumb shall take the design title from `design/index.md`, the part name from the folder of the current chapter, and the chapter title from its level-1 heading.

### Contents breadcrumb
The PDF footer shall show `Contents` as the chapter title on the contents page.

### Chapter page breaks
The PDF shall start each chapter on a new page.

### Chapter title style
The PDF shall show the chapter style in brackets in small type at the end of each chapter title.

### Paragraph spacing
The PDF shall set paragraph leading to 0.8em and paragraph spacing to 1em.

### List spacing
The PDF shall use paragraph leading as the spacing between items of a tight list.

### Heading spacing
The PDF shall place 1.4em before a chapter title and 0.7em after it.

### Section heading spacing
The PDF shall place 1em before a section heading and 0.45em after it.

### Subsection heading spacing
The PDF shall place 0.8em before a subsection heading and 0.35em after it.

### Block spacing
The PDF shall separate code blocks and tables from surrounding text with at least 1em of space.

### Installed template
maid shall create the same breadcrumb template in every project that it installs.

### Unnumbered headings
The design store shall contain no chapter or section heading that starts with a position number; numbered lists are only for sequences such as steps, tasks and roadmap milestones.

### Index files
When maid creates a chapter, maid shall create `design/index.md` and `design/index.typ` if they do not exist, and shall commit them with the chapter.

### Index is not a chapter
The design store shall not load `design/index.md` as a chapter.

## Frontmatter reference

| Field | Type | Meaning |
|---|---|---|
| `style` | string | A style from the style registry. |
| `summary` | string | At most 60 words. What the chapter covers and who needs it. |
| `links` | list | Names of related chapters and sections. |

## Registered styles

| Style | Standard | Use for | Card | Validator | v1 enforcement |
|---|---|---|---|---|---|
| `ste` | ASD-STE100 Simplified Technical English | descriptive prose, procedures | `brand/content-style.md#simplified-technical-english` | built-in: sentence length, voice, one instruction per sentence, glossary terms | error |
| `ears` | EARS (Easy Approach to Requirements Syntax) | requirements | `brand/content-style.md#ears-requirements` | built-in: pattern match on each requirement | error |
| `sbvr-se` | SBVR Structured English | vocabulary, business rules | `brand/content-style.md#sbvr-structured-english` | built-in: keyword and term check | error |
| `gherkin` | Gherkin | acceptance criteria, examples | `brand/content-style.md#gherkin` | Gherkin parser | error |
| `ace` | Attempto Controlled English | statements that need logical precision | `brand/content-style.md#attempto-controlled-english` | external: APE parser | advice until the adapter exists |

Formalized English is not registered. maid has no validator that it can run for it. ACE stays registered with advice-only enforcement. The APE adapter is planned after v1.

## Requirements: styles

### Registered styles only
maid shall reject a chapter whose `style` value is not a registered style.

### Style card
Each registered style shall have a style card that states the rules, gives correct and incorrect examples, and fits in 1500 tokens.

### Validator contract
Each validator shall take a Markdown file or a code block as input and shall return a list of findings, where each finding has a location, a rule, a severity and a message.

### Enforcement levels
Each registered style shall have an enforcement level of `error` or `advice`, and only findings from styles at level `error` shall fail a gate or a docs work item.

### Card in context packet
When a context packet includes a section, maid shall include the style card of the chapter style and of each embedded style in that section.

### Scope of a validator
A validator shall check only the content that its style governs: the chapter body for the chapter style, and fenced blocks for embedded styles. The validator shall exclude frontmatter, tables and code blocks of other languages.

### New styles
When a user adds a style, maid shall require a style card and an enforcement level, and shall set the enforcement level to `advice` until a validator is configured.

## Validator rules for EARS requirements

An EARS requirement is the first paragraph after a requirement heading. The `<system>` is a named component or `maid`.

| Pattern | Template |
|---|---|
| Ubiquitous | The `<system>` shall `<response>`. |
| Event-driven | When `<trigger>`, the `<system>` shall `<response>`. |
| State-driven | While `<state>`, the `<system>` shall `<response>`. |
| Unwanted behaviour | If `<condition>`, then the `<system>` shall `<response>`. |
| Optional feature | Where `<feature>`, the `<system>` shall `<response>`. |
| Complex | A combination of the keywords above, in the order Where, While, When or If. |
