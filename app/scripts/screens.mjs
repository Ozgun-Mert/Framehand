// Pictures of every screen at three widths, in a browser with the pretend
// backend (plan M9 5), plus checks that can't be seen in a unit test: nothing
// sticks out sideways, no errors, and the menus and keys work.
//
//   npm run build:pretend && node scripts/screens.mjs [folder]
//
// It uses the Chrome or Edge that's installed (SCREENS_CHANNEL picks one).
import { mkdir } from "node:fs/promises";
import { chromium } from "playwright-core";
import { preview } from "vite";

const out = process.argv[2] ?? "screens";
await mkdir(out, { recursive: true });
const server = await preview({ mode: "pretend", build: { outDir: "dist-pretend" }, preview: { port: 4173 } });
const browser = await chromium.launch({ channel: process.env.SCREENS_CHANNEL ?? "chrome" });
const problems = [];

/** One picture. `act` gets the page to the state worth seeing. */
async function shot(scene, width, name = scene, act = async () => {}) {
  const page = await browser.newPage({ viewport: { width, height: width === 900 ? 640 : 860 } });
  const where = `${name} at ${width}`;
  page.on("pageerror", (e) => problems.push(`${where}: ${e.message}`));
  page.on("console", (m) => { if (m.type() === "error") problems.push(`${where}: ${m.text()}`); });
  try {
    await page.goto(`http://localhost:4173/?scene=${scene}`);
    await page.waitForSelector(".app main > *");
    await page.waitForTimeout(500);
    await act(page);
    await page.waitForTimeout(150);
    const wide = await page.evaluate(() => [...document.querySelectorAll("main, nav, .chat-scroll, .composer, .preview, .page, .menu, .settings-body")]
      .filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => `${e.className || e.tagName} ${e.scrollWidth} > ${e.clientWidth}`));
    if (wide.length) problems.push(`${where}: sticks out: ${wide.join("; ")}`);
    await page.screenshot({ path: `${out}/${name}-${width}.png` });
  } catch (e) {
    problems.push(`${where}: ${e.message.split("\n")[0]}`);
    await page.screenshot({ path: `${out}/${name}-${width}-failed.png` }).catch(() => {});
  }
  await page.close();
}

function same(got, want, what) {
  if (JSON.stringify(got) !== JSON.stringify(want)) problems.push(`${what}: ${JSON.stringify(got)}, not ${JSON.stringify(want)}`);
}

for (const width of [900, 1280, 1920]) {
  await shot("chat", width, "chat", async (page) => {
    // The owner's turn: two texts and one gray line, nothing technical.
    same(await page.locator(".steps > .fold").allInnerTexts(), ["Looked through the project, edited the timeline, checked 2 frames, checked the video for problems"], "gray lines");
    same(await page.locator(".said").count(), 2, "texts");
    const log = await page.locator("[role=log]").innerText();
    if (/_|\brev\b|\{|checkpoint|started|\$/.test(log)) problems.push(`technical words in the chat: ${log}`);
  });
  for (const scene of ["new", "start", "empty", "working", "cards", "trouble", "memory", "editor"]) await shot(scene, width);
  await shot("chat", width, "steps-open", async (page) => {
    await page.click(".steps > .fold");
    await page.click(".steps li:nth-child(2) .fold");
  });
  await shot("chat", width, "models", async (page) => {
    await page.click(".model");
    await page.hover(".menu button:has-text('Effort')");
    await page.waitForSelector(".menu >> nth=1");
  });
  await shot("chat", width, "video-menu", (page) => page.click(".row-item.video.on", { button: "right" }));
  await shot("chat", width, "restore", async (page) => { await page.hover(".mine"); });
  await shot("chat", width, "search", async (page) => { await page.keyboard.press("Control+k"); await page.keyboard.type("te"); });
  await shot("chat", width, "settings", async (page) => { await page.click(".side-button:has-text('Settings')"); await page.click(".settings nav button:has-text('Generation')"); });
  await shot("editor", width, "editor-chat", (page) => page.click(".ed-bar button:has-text('Agent')"));
}

// How it behaves.
await shot("chat", 1280, "behave", async (page) => {
  const shown = (sel) => page.locator(sel).count();
  await page.keyboard.press("Control+b");
  same(await shown(".sidebar"), 0, "Ctrl+B hides the sidebar");
  await page.keyboard.press("Control+b");
  await page.click("[aria-label='Hide the preview']");
  same(await shown(".preview"), 0, "the preview closes");
  // Keys 1 to 9 pick a model; one without levels has no Effort line.
  await page.click(".model");
  await page.keyboard.press("4");
  same((await page.innerText(".model")).trim(), "Small 2.0", "key 4");
  await page.click(".model");
  same(await shown(".menu button:has-text('Effort')"), 0, "no Effort for this model");
  await page.keyboard.press("Escape");
  await page.fill("textarea", "Make it blue");
  await page.keyboard.press("Enter");
  await page.waitForSelector("text=Done with “Make it blue”.");
  same(await page.inputValue("textarea"), "", "the box empties");
  // Rename from the right-click menu.
  await page.click(".row-item.video.on", { button: "right" });
  await page.click(".menu button:has-text('Rename')");
  await page.keyboard.type("Blue forms");
  await page.keyboard.press("Enter");
  await page.waitForSelector(".topbar .title:has-text('Blue forms')");
  await page.keyboard.press("Control+n");
  await page.waitForSelector(".new-video");
});
await shot("chat", 900, "narrow-preview", async (page) => {
  same(await page.locator(".preview").count(), 0, "the preview closes by itself on a small window");
  await page.click("[aria-label='Show the preview']");
  same(await page.locator(".preview").count(), 1, "and opens over the chat");
});

await browser.close();
await new Promise((r) => server.httpServer.close(r));
if (problems.length) { console.error(problems.join("\n")); process.exit(1); }
console.log(`Pictures in ${out}/`);
