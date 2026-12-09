import { appTypes, request, type Answer } from "./api";

type Attribute = {
  type?: string;
  required?: boolean;
  readOnly?: boolean;
  description?: string;
  format?: string;
  enum?: string[];
  maxLength?: number;
  default?: unknown;
};
type Resource = { type: string; description: { attributes: Record<string, Attribute> } };
type Row = { id: string; attributes: Record<string, unknown> };

// Columns every row has that the owner does not edit here.
const HIDDEN = new Set(["owner", "visibility", "created_at", "updated_at"]);

const nav = document.querySelector<HTMLElement>("#types")!;
const list = document.querySelector<HTMLElement>("#list")!;
const formArea = document.querySelector<HTMLElement>("#form")!;
let resources: Resource[] = [];
let current: Resource | undefined;

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Partial<HTMLElementTagNameMap[K]> & Record<string, unknown> = {},
  ...children: (Node | string)[]
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  Object.assign(node, props);
  node.append(...children);
  return node;
}

function editable(resource: Resource): [string, Attribute][] {
  return Object.entries(resource.description.attributes).filter(([name, a]) => !a.readOnly && !HIDDEN.has(name));
}

function label(name: string, a: Attribute): string {
  return a.description ?? name.replaceAll("_", " ");
}

function errorText(answer: Answer): string {
  const errors: { detail?: string; title?: string }[] = answer.body?.errors ?? [];
  return errors.map((e) => e.detail ?? e.title).join(" ") || `The store answered ${answer.status}.`;
}

async function start(): Promise<void> {
  const [catalog, own] = await Promise.all([request("GET", "/"), appTypes()]);
  resources = (catalog.body.meta.resources as Resource[]).filter((r) => own.includes(r.type));
  resources.sort((a, b) => own.indexOf(a.type) - own.indexOf(b.type));
  nav.replaceChildren(
    ...resources.map((r) => el("button", { type: "button", textContent: r.type, onclick: () => show(r) })),
  );
  if (resources[0]) await show(resources[0]);
}

async function show(resource: Resource): Promise<void> {
  current = resource;
  for (const button of nav.querySelectorAll("button")) {
    button.setAttribute("aria-current", String(button.textContent === resource.type));
  }
  formArea.hidden = true;
  list.hidden = false;
  const answer = await request("GET", `/${resource.type}?page[size]=100&sort=-updated_at`);
  const rows: Row[] = answer.status === 200 ? answer.body.data : [];
  const [first] = editable(resource);
  const items = rows.map((row) => {
    const title = String(row.attributes[first?.[0] ?? ""] ?? row.id);
    const when = row.attributes.updated_at ? new Date(String(row.attributes.updated_at)).toLocaleString() : "";
    return el("li", {}, el("button", { type: "button", onclick: () => edit(resource, row) }, title, el("small", { textContent: when })));
  });
  list.replaceChildren(
    el(
      "div",
      { className: "bar" },
      el("h2", { textContent: `${resource.type}s` }),
      el("button", { type: "button", className: "primary", textContent: "New", onclick: () => edit(resource) }),
    ),
    answer.status === 200
      ? items.length
        ? el("ul", { className: "rows" }, ...items)
        : el("p", { className: "empty", textContent: `No ${resource.type}s yet.` })
      : el("p", { className: "error", textContent: errorText(answer) }),
  );
}

function field(name: string, a: Attribute, value: unknown): HTMLElement {
  const shown = value ?? a.default;
  if (a.type === "boolean") {
    const input = el("input", { type: "checkbox", name, checked: shown === true });
    return el("label", { className: "check" }, input, label(name, a));
  }
  let input: HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement;
  if (a.enum) {
    input = el("select", { name }, ...(a.required ? [] : [el("option", { value: "", textContent: "" })]),
      ...a.enum.map((v) => el("option", { value: v, textContent: v })));
  } else if (a.type === "string" && (a.maxLength === undefined || a.maxLength > 500) && !a.format) {
    input = el("textarea", { name });
  } else {
    const kind = a.type === "integer" || a.type === "number" ? "number"
      : a.format === "date" ? "date"
      : a.format === "date-time" ? "datetime-local"
      : a.format === "email" ? "email"
      : "text";
    input = el("input", { type: kind, name });
    if (a.type === "number") input.step = "any";
    if (a.maxLength) input.maxLength = a.maxLength;
  }
  input.required = a.required === true;
  if (shown !== undefined && shown !== null) {
    input.value = a.format === "date-time" ? String(shown).slice(0, 16) : String(shown);
  }
  return el("label", {}, label(name, a), input);
}

function read(form: HTMLFormElement, resource: Resource, before?: Row): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [name, a] of editable(resource)) {
    const input = form.elements.namedItem(name) as HTMLInputElement;
    let value: unknown;
    if (a.type === "boolean") value = input.checked;
    else if (input.value === "") value = null;
    else if (a.type === "integer") value = Number.parseInt(input.value, 10);
    else if (a.type === "number") value = Number(input.value);
    else if (a.format === "date-time") value = new Date(input.value).toISOString();
    else value = input.value;
    // A new row leaves out what was not filled in, so defaults apply.
    if (value === null && !before) continue;
    out[name] = value;
  }
  return out;
}

function edit(resource: Resource, row?: Row): void {
  list.hidden = true;
  formArea.hidden = false;
  const message = el("p", { className: "error", role: "alert" });
  const form = el("form", { noValidate: false });
  let confirming = false;
  const remove = el("button", {
    type: "button",
    className: "danger",
    textContent: "Delete",
    onclick: async () => {
      if (!row) return;
      if (!confirming) {
        confirming = true;
        remove.textContent = "Delete for good";
        return;
      }
      const answer = await request("DELETE", `/${resource.type}/${row.id}`);
      if (answer.status === 204) await show(resource);
      else message.textContent = errorText(answer);
    },
  });
  form.append(
    el("div", { className: "bar" }, el("h2", { textContent: row ? `Edit ${resource.type}` : `New ${resource.type}` })),
    ...editable(resource).map(([name, a]) => field(name, a, row?.attributes[name])),
    message,
    el(
      "div",
      { className: "actions" },
      el("button", { type: "submit", className: "primary", textContent: "Save" }),
      el("button", { type: "button", className: "plain", textContent: "Cancel", onclick: () => show(resource) }),
      el("span", { className: "spacer" }),
      ...(row ? [remove] : []),
    ),
  );
  form.onsubmit = async (event) => {
    event.preventDefault();
    const attributes = read(form, resource, row);
    const answer = row
      ? await request("PATCH", `/${resource.type}/${row.id}`, { data: { type: resource.type, id: row.id, attributes } })
      : await request("POST", `/${resource.type}`, { data: { type: resource.type, attributes } });
    if (answer.status === 200 || answer.status === 201) await show(resource);
    else message.textContent = errorText(answer);
  };
  formArea.replaceChildren(form);
  form.querySelector<HTMLElement>("input, select, textarea")?.focus();
}

start().catch((error) => {
  list.replaceChildren(el("p", { className: "error", textContent: `The store could not be opened: ${error}` }));
});
