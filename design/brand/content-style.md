---
style: ste
summary: >
  The style cards for the writing styles that the book uses. Each card gives
  the rules of one style, with correct and incorrect examples. Read the card
  of a chapter's style before you write in that chapter.
links: [documentation, visual-identity]
---

# Content style

Status: **Implemented**: `scripts/check-design.ts` validates `ste` and `ears`.
The other styles have cards but no validator in this repository.

Each chapter declares one style in its frontmatter. The rules for styles,
validators and enforcement are in
[Developer documentation](../governance/documentation.md). A card fits in 1500
tokens. Examples are in code blocks, so the validators do not check them.

## Simplified Technical English

Standard: ASD-STE100. Use it for descriptive text and procedures.

Rules:

- Write sentences of 25 words or fewer in descriptive text.
- Write steps of 20 words or fewer.
- Give one instruction in each step.
- Put a step in a numbered list when the order is important.
- Write paragraphs of 6 sentences or fewer.
- Use the active voice in steps. Use the active voice in descriptive text when
  you can.
- Use one word for one meaning. Use the same term for the same thing in all
  chapters.
- Use simple tenses: present, past and future.
- Write the subject of the sentence. Do not leave it out.
- Use a colon to introduce a list.
- Count inline code as one word.

Correct:

```text
The server reads the schema files when it starts. It then plans a migration.
1. Stop the server.
2. Copy the database file.
```

Incorrect:

```text
Upon startup, the schema files are read and a migration is subsequently
planned by the server, after which it is applied if there are no conflicts.
1. Stop the server and copy the database file.
```

## EARS requirements

Standard: EARS, the Easy Approach to Requirements Syntax. Use it for
requirements.

A requirement is the first paragraph after a level-3 heading in a section
whose level-2 heading starts with "Requirements". The heading names the
requirement. The system is a named component, such as "the server", or
`maid`.

| Pattern | Template |
|---|---|
| Ubiquitous | The `<system>` shall `<response>`. |
| Event-driven | When `<trigger>`, the `<system>` shall `<response>`. |
| State-driven | While `<state>`, the `<system>` shall `<response>`. |
| Unwanted behaviour | If `<condition>`, then the `<system>` shall `<response>`. |
| Optional feature | Where `<feature>`, the `<system>` shall `<response>`. |
| Complex | The keywords above together, in the order Where, While, When or If. |

Rules:

- Write one requirement in each sentence.
- Use "shall" for a requirement. Use "shall not" for a prohibition.
- Do not use "should", "may" or "must" in a requirement.
- Write a response that a test can check.
- Put the reason after the requirement, in a new paragraph.

Correct:

```text
### Session expiry
When a session is idle for 30 minutes, the server shall end the session.
```

Incorrect:

```text
### Session expiry
Sessions should probably expire after a while if nothing happens.
```

## SBVR Structured English

Standard: SBVR Structured English, from the OMG Semantics of Business
Vocabulary and Rules. Use it for vocabulary and business rules.

Rules:

- Define each term once, in a sentence of the form "A `<term>` is …".
- Start a rule with a modal keyword. The keywords are "It is obligatory
  that", "It is prohibited that", "It is permitted that", "It is necessary
  that" and "It is impossible that".
- Use quantifiers: "each", "some", "at least one", "at most one", "exactly
  one".
- Use only terms that the vocabulary defines.

Correct:

```text
A row owner is the user who created the row.
It is obligatory that each row has exactly one row owner.
```

Incorrect:

```text
Rows need an owner, normally whoever made them.
```

## Gherkin

Standard: Gherkin, the language of Cucumber. Use it for acceptance criteria
and examples, in a `gherkin` code block.

Rules:

- Start with `Feature:` and a short name.
- Give each example as a `Scenario:` with `Given`, `When` and `Then` steps.
- Use `And` to add a step of the same kind.
- Write one behaviour in each scenario.
- Write steps that a test can run.

Correct:

```text
Feature: Private notes
  Scenario: Another user cannot read a note
    Given Ana owns a note
    When Ben requests that note
    Then the server answers 404
```

Incorrect:

```text
Feature: Notes
  Scenario: Notes work
    Given some notes and users and the right setup, everything is fine
```

## Attempto Controlled English

Standard: Attempto Controlled English (ACE). Use it for statements that need
logical precision. The APE parser can read it. The book has no adapter for
APE, so ACE findings are advice.

Rules:

- Write each sentence so that it has exactly one meaning.
- Use "every", "a", "no" and "if … then" for logic.
- Use one noun for one thing. Do not use pronouns that can refer to two
  things.
- Write numbers and names in full.

Correct:

```text
Every user owns a key. If a user is revoked then no certificate of the user is valid.
```

Incorrect:

```text
Users have keys, and when they are revoked these stop working.
```
