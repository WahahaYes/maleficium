import { type ChildProcess, spawn } from 'node:child_process';
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import path from 'node:path';
import { test as base, expect } from '@playwright/test';

const FOLDER = path.resolve(import.meta.dirname, '../target/window-tests');
/** The name under which WebDriver sends an element. */
const ELEMENT = 'element-6066-11e4-a52e-4f735466cecf';
/** Keys that hold others down. */
const HELD = { Control: '\uE009', Shift: '\uE008' };
const NAMED: Record<string, string> = { Enter: '\uE007', Escape: '\uE00C', End: '\uE010' };

/** What an element is found by: a selector, and its label or whole text. */
type Which = [css: string, name?: string];

/**
 * The app on a paper of the test's own, with the user's hands on its window. What it shows is
 * looked at until it is as expected; `press`, `type` and `click` act once.
 */
export class App {
  /** The open project's folder. */
  readonly project: string;
  /** The user's home. */
  readonly home: string;
  private readonly folder: string;
  private driver?: ChildProcess;
  private session = '';

  /** `place` tells apart the apps that run at once. */
  constructor(place: number) {
    // Short, since the app's socket is in it, whose path the system limits.
    this.folder = path.join(FOLDER, String(place));
    this.home = path.join(this.folder, 'home');
    // The project that the app opens at its first start.
    this.project = path.join(this.folder, 'data/maleficium-welcome');
  }

  /** Starts the app with these files in its project. */
  async start(files: Record<string, string | Buffer>) {
    rmSync(this.folder, { recursive: true, force: true });
    for (const dir of [this.home, this.project]) mkdirSync(dir, { recursive: true });
    mkdirSync(path.join(this.folder, 'run'), { mode: 0o700 });
    for (const [rel, text] of Object.entries(files)) this.write(rel, text);

    const port = await freePort();
    this.driver = spawn(process.env.MFW_WEBDRIVER ?? 'WebKitWebDriver', [`--port=${port}`], {
      env: {
        PATH: process.env.PATH,
        DISPLAY: process.env.DISPLAY,
        XAUTHORITY: process.env.XAUTHORITY,
        DBUS_SESSION_BUS_ADDRESS: process.env.DBUS_SESSION_BUS_ADDRESS,
        HOME: this.home,
        XDG_RUNTIME_DIR: path.join(this.folder, 'run'),
        // GTK would find a Wayland desktop of the user's.
        GDK_BACKEND: 'x11',
        LANG: 'C.UTF-8',
        MFW_ENGINE: process.env.MFW_ENGINE,
        MFW_TEX: process.env.MFW_TEX,
        TAURI_WEBVIEW_AUTOMATION: 'true',
      },
      stdio: 'ignore',
      // A group of its own, which ends with the test.
      detached: true,
    });
    const address = `http://127.0.0.1:${port}/session`;
    await expect(async () => {
      await fetch(`http://127.0.0.1:${port}/status`);
    }).toPass();
    const binary = process.env.MFW_PROGRAM;
    const args = ['--data-dir', path.join(this.folder, 'data'), '--cache-dir', `${FOLDER}/cache`];
    const capabilities = { alwaysMatch: { 'webkitgtk:browserOptions': { binary, args } } };
    const { sessionId } = await ask<{ sessionId: string }>(address, { capabilities });
    this.session = `${address}/${sessionId}`;
    await ask(`${this.session}/window/rect`, { x: 0, y: 0, width: 1400, height: 900 });
  }

  end() {
    if (this.driver?.pid) process.kill(-this.driver.pid, 'SIGKILL');
  }

  write(rel: string, text: string | Buffer) {
    const file = path.join(this.project, rel);
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, text);
  }

  read(rel: string): string {
    return this.bytes(rel).toString();
  }

  bytes(rel: string): Buffer {
    return readFileSync(path.join(this.project, rel));
  }

  picture(): Promise<string> {
    return ask<string>(`${this.session}/screenshot`);
  }

  /** Runs `script`, the body of a function of `args`, in the window or the frame it is in. */
  run<T>(script: string, ...args: unknown[]): Promise<T> {
    return ask<T>(`${this.session}/execute/sync`, { script, args });
  }

  /** The text of what is shown of `css`, each element's own. */
  texts(css: string): Promise<string[]> {
    return this.run(
      'return [...document.querySelectorAll(arguments[0])].filter((e) => e.checkVisibility()).map((e) => e.innerText.trim())',
      css,
    );
  }

  /** Clicks an element once it is there, with the mouse. */
  async click(...which: Which) {
    // Refused, without a click, while a menu that closes still covers it.
    await expect(async () => {
      const element = await this.find(...which);
      await ask(`${this.session}/element/${element}/click`, {});
    }).toPass();
  }

  /** Picks a command from a menu of the menu bar. */
  async pick(menu: string, command: string) {
    await this.click('[role=menubar] button', menu);
    await this.click('[role=menu] [role^=menuitem]', command);
  }

  /** Opens a file from the file tree. */
  async open(rel: string) {
    await this.click('[data-path]', rel);
    await expect.poll(async () => (await this.tabs())[0]).toBe(rel);
  }

  /** The open files by name, the one on show first, each with a mark for unsaved text. */
  async tabs(): Promise<string[]> {
    const files = '[aria-label="Open files"] [role=tab]';
    const [on, off] = [`${files}[aria-selected=true]`, `${files}[aria-selected=false]`];
    return [...(await this.texts(on)), ...(await this.texts(off))];
  }

  /** Types text where the focus is. */
  type(text: string) {
    return this.keys([...text].flatMap((key) => stroke(key)));
  }

  /** Presses a key, such as `Escape` or `Control+Shift+p`. */
  press(chord: string) {
    const names = chord.split('+');
    const key = names.pop() ?? '';
    const held = names.map((name) => HELD[name as keyof typeof HELD]);
    return this.keys([
      ...held.map((value) => ({ type: 'keyDown', value })),
      ...stroke(NAMED[key] ?? key),
      ...held.map((value) => ({ type: 'keyUp', value })),
    ]);
  }

  /** Puts the caret at the end of the text in the editor. */
  async toEnd() {
    await this.click('.cm-content');
    await this.press('Control+End');
  }

  /** What the editor shows of its file. */
  async shown(): Promise<string> {
    return this.run(
      'return [...document.querySelectorAll(".cm-line")].map((l) => l.textContent).join("\\n")',
    );
  }

  /** Goes into the frame `css` of where it is, with `..` back out of one, with null out of all. */
  async frame(css: string | null) {
    if (css === '..') return void (await ask(`${this.session}/frame/parent`, {}));
    const id = css && { [ELEMENT]: await this.find(css) };
    await ask(`${this.session}/frame`, { id });
  }

  /** Whether the app still answers. */
  isThere(): Promise<boolean> {
    return this.run('return true').then(
      () => true,
      () => false,
    );
  }

  private keys(actions: object[]) {
    return ask(`${this.session}/actions`, { actions: [{ type: 'key', id: 'keyboard', actions }] });
  }

  /** Waits for an element that is shown. */
  async find(css: string, name?: string): Promise<string> {
    let found: Record<string, string> | null = null;
    await expect(async () => {
      found = await this.run(
        `const [css, name] = arguments;
         // A click would miss what a menu or dialog still moves.
         const moves = (a) => a.playState === 'running' && a.effect.getComputedTiming().endTime < 1e4;
         if (document.getAnimations().some(moves)) return null;
         // Some labels are shown in capitals.
         const label = (e) => e.getAttribute('aria-label') ?? e.innerText.split('\\n')[0].trim();
         const isNamed = (e) => name === null || label(e).toLowerCase() === name.toLowerCase();
         return [...document.querySelectorAll(css)].find(
           (e) => e.checkVisibility() && isNamed(e)) ?? null;`,
        css,
        name ?? null,
      );
      expect(found, `${css} ${name ?? ''}`).not.toBeNull();
    }).toPass();
    return found![ELEMENT];
  }
}

const stroke = (value: string) => [
  { type: 'keyDown', value },
  { type: 'keyUp', value },
];

/** Sends a WebDriver command, or asks for what needs none, and gives the answer. */
async function ask<T>(address: string, command?: object): Promise<T> {
  const response = await fetch(address, {
    method: command ? 'POST' : 'GET',
    body: JSON.stringify(command),
    // An app that did not start answers nothing.
    signal: AbortSignal.timeout(20_000),
  });
  const { value } = (await response.json()) as { value: T };
  if (!response.ok) throw new Error(`${address}: ${JSON.stringify(value)}`);
  return value;
}

function freePort(): Promise<number> {
  return new Promise((give, fail) => {
    const server = createServer().on('error', fail);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      server.close(() => {
        if (address && typeof address === 'object') give(address.port);
      });
    });
  });
}

/** Gives a test an app, which it starts itself. */
export const test = base.extend<{ app: App }>({
  app: async ({}, give, info) => {
    const app = new App(info.parallelIndex);
    await give(app);
    if (info.status !== info.expectedStatus) {
      const picture = await app.picture().catch(() => '');
      writeFileSync(info.outputPath('window.png'), picture, 'base64');
    }
    app.end();
  },
});
