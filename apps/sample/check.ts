// Drives the sample app's screens in headless Chrome against a real device
// store, through the test bridge: lists, creates, edits and deletes rows, then
// restarts the bridge to check the data was kept.
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Page } from "playwright-core";

const here = import.meta.dir;
const folder = mkdtempSync(join(tmpdir(), "srs-sample-"));
const port = 4000 + Math.floor(Math.random() * 2000);
const url = `http://127.0.0.1:${port}/`;
const chrome = process.env.CHROME ?? "/usr/bin/google-chrome";

function fail(message: string): never {
  throw new Error(message);
}

async function startBridge() {
  const build = Bun.spawnSync(["cargo", "build", "-q", "--manifest-path", join(here, "bridge/Cargo.toml")], {
    stdout: "inherit",
    stderr: "inherit",
  });
  if (build.exitCode !== 0) fail("the bridge did not build");
  const bridge = Bun.spawn([join(here, "bridge/target/debug/srs-sample-bridge"), folder, String(port)], {
    stdout: "pipe",
    stderr: "inherit",
  });
  for (let i = 0; i < 100; i++) {
    try {
      if ((await fetch(`${url}types`)).ok) return bridge;
    } catch {}
    await Bun.sleep(100);
  }
  bridge.kill();
  fail("the bridge did not start");
}

async function rowTitles(page: Page): Promise<string[]> {
  await page.waitForSelector("#list:not([hidden]) .bar");
  return page.$$eval("ul.rows li button", (buttons) => buttons.map((b) => b.childNodes[0]?.textContent ?? ""));
}

const steps: string[] = [];
function pass(step: string) {
  steps.push(step);
  console.log(`ok - ${step}`);
}

let bridge = await startBridge();
const browser = await chromium.launch({ executablePath: chrome, headless: true });
try {
  const page = await browser.newPage({ viewport: { width: 390, height: 780 } });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto(url);

  const tabs = await page.$$eval("nav button", (b) => b.map((x) => x.textContent));
  if (tabs.join(",") !== "note,task") fail(`tabs were ${tabs}`);
  if ((await rowTitles(page)).length !== 0) fail("a new store had notes");
  pass("lists the app's resources and an empty note list");

  await page.click("text=New");
  await page.fill("input[name=title]", "Shopping");
  await page.fill("textarea[name=body]", "milk, bread");
  await page.click("button[type=submit]");
  if ((await rowTitles(page)).join() !== "Shopping") fail("the new note is not listed");
  pass("creates a note");

  await page.click("ul.rows li button");
  await page.fill("input[name=title]", "");
  await page.click("button[type=submit]");
  await page.waitForTimeout(200);
  if (!(await page.isVisible("#form:not([hidden])"))) fail("an empty required title was accepted");
  await page.fill("input[name=title]", "Groceries");
  await page.click("button[type=submit]");
  if ((await rowTitles(page)).join() !== "Groceries") fail("the edit was not saved");
  pass("edits a note, and the form keeps a required field");

  await page.click("nav >> text=task");
  await page.click("text=New");
  const priority = await page.inputValue("select[name=priority]");
  if (priority !== "normal") fail(`the priority default was ${priority}`);
  await page.fill("input[name=title]", "Call the garage");
  await page.check("input[name=done]");
  await page.selectOption("select[name=priority]", "high");
  await page.fill("input[name=due]", "2027-01-15");
  await page.click("button[type=submit]");
  if ((await rowTitles(page)).join() !== "Call the garage") fail("the task is not listed");
  await page.click("ul.rows li button");
  const saved = {
    done: await page.isChecked("input[name=done]"),
    priority: await page.inputValue("select[name=priority]"),
    due: await page.inputValue("input[name=due]"),
  };
  if (!saved.done || saved.priority !== "high" || saved.due !== "2027-01-15") fail(`the task read back as ${JSON.stringify(saved)}`);
  pass("builds a form from a second schema: checkbox, choice and date");

  await page.click("text=Delete");
  await page.click("text=Delete for good");
  if ((await rowTitles(page)).length !== 0) fail("the task was not deleted");
  pass("deletes a task after a second press");

  await page.screenshot({ path: join(here, "dist/screenshot.png") });
  if (errors.length) fail(`page errors: ${errors.join("; ")}`);

  bridge.kill();
  await bridge.exited;
  bridge = await startBridge();
  await page.goto(url);
  if ((await rowTitles(page)).join() !== "Groceries") fail("the note was not kept across a restart");
  pass("keeps the data when the store is opened again");
} finally {
  await browser.close();
  bridge.kill();
  rmSync(folder, { recursive: true, force: true });
}
console.log(`${steps.length} checks passed`);
