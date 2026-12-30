import { type ChildProcess, execFileSync, spawn } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { createInterface } from 'node:readline';

const CHECKOUT = path.resolve(import.meta.dirname, '..');
const FOLDER = path.join(CHECKOUT, 'target/page-tests');
const PROJECT = path.join(FOLDER, 'project');

/** Where the exported pages are, each in a folder of its name. */
export const PAGES = path.join(FOLDER, 'pages');

/** Exports the pages that the tests open, with the built `maleficium`. */
export default async function exportPages() {
  rmSync(FOLDER, { recursive: true, force: true });
  mkdirSync(path.join(FOLDER, 'home'), { recursive: true });
  mkdirSync(PAGES);
  cpSync(path.join(import.meta.dirname, 'papers'), PROJECT, { recursive: true });
  cpSync(path.join(CHECKOUT, 'embed-runtime/tex'), PROJECT, { recursive: true });

  for (const [main, name] of [
    ['paper.tex', 'the garden'],
    ['left.tex', 'left'],
    ['top.tex', 'top'],
    ['off.tex', 'off'],
    ['reach.tex', 'reach'],
  ]) {
    const out = path.join(PAGES, name);
    execFileSync(needed('MFW_PROGRAM'), ['export', PROJECT, '--main', main, '--out', out], {
      env: environment(),
      stdio: 'pipe',
    });
  }

  // The page that a preview shows, before and after an author's changes.
  const agent = new Agent();
  await agent.start();
  await agent.preview('before');
  edit('paper.tex', '\\section{Soil}', '\\section{Weather}\nIt rained.\n\n\\section{Soil}');
  edit('widgets/box/index.html', '`${root', '`Changed, ${root');
  await agent.preview('after');
  agent.leave();
}

/** Replaces the one place in a file of the project that holds `text`. */
function edit(rel: string, text: string, by: string) {
  const file = path.join(PROJECT, rel);
  const parts = readFileSync(file, 'utf8').split(text);
  if (parts.length !== 2) throw new Error(`${rel} holds ${text} ${parts.length - 1} times`);
  writeFileSync(file, parts.join(by));
}

/** What the variable `name` says, a path that exists. */
function needed(name: string): string {
  const file = process.env[name] ?? '';
  if (!existsSync(file)) {
    throw new Error(`set ${name}, or run \`make test-page\`, which does: nothing is at "${file}"`);
  }
  return file;
}

/** No variable of the user's but the ones named here, and no display. */
function environment(): NodeJS.ProcessEnv {
  return {
    PATH: process.env.PATH,
    HOME: path.join(FOLDER, 'home'),
    DISPLAY: '',
    WAYLAND_DISPLAY: '',
    MFW_DATA_DIR: path.join(FOLDER, 'data'),
    MFW_ENGINE: needed('MFW_ENGINE'),
    MFW_TEX: needed('MFW_TEX'),
    SOURCE_DATE_EPOCH: '1764000000',
  };
}

interface Answer {
  id?: number;
  result: { isError?: boolean; structuredContent: ToolAnswer };
}

/** The fields used here of what a tool answers. */
interface ToolAnswer {
  rootId: string;
  job: string;
  state: { outcome?: { exported?: { path: string } } };
}

/** An agent's end of `maleficium --mcp`. Only an agent gets a preview without a window. */
class Agent {
  private readonly program: ChildProcess;
  private readonly answers: AsyncIterator<string>;
  private asked = 0;

  constructor() {
    const program = spawn(needed('MFW_PROGRAM'), ['--mcp'], {
      env: environment(),
      stdio: ['pipe', 'pipe', 'inherit'],
    });
    this.program = program;
    this.answers = createInterface({ input: program.stdout })[Symbol.asyncIterator]();
  }

  async start() {
    await this.ask('initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
      clientInfo: { name: 'a test', version: '1' },
    });
    this.send({ method: 'notifications/initialized' });
  }

  /** Compiles the paper and copies its preview to the page `name`. */
  async preview(name: string) {
    const { rootId } = await this.call('session', { action: 'grant', path: PROJECT });
    const paper = { rootId, mainRel: 'paper.tex' };
    await this.finish('paper', { action: 'start', ...paper });
    const { state } = await this.finish('export_write', {
      action: 'preview',
      open: false,
      ...paper,
    });
    const page = state.outcome?.exported?.path;
    if (!page) throw new Error(`no preview: ${JSON.stringify(state)}`);
    cpSync(path.dirname(page), path.join(PAGES, name), { recursive: true });
  }

  leave() {
    this.program.stdin?.end();
  }

  /** Starts a job and waits for its end. */
  private async finish(tool: string, call: object) {
    const { job } = await this.call(tool, call);
    return this.call('paper', { action: 'poll', job, waitMs: 60_000 });
  }

  private async call(tool: string, call: object) {
    const { result } = await this.ask('tools/call', { name: tool, arguments: call });
    if (result.isError) throw new Error(`${tool}: ${JSON.stringify(result)}`);
    return result.structuredContent;
  }

  private async ask(method: string, params: object) {
    const id = ++this.asked;
    this.send({ id, method, params });
    for (;;) {
      const { value, done } = await this.answers.next();
      if (done) throw new Error('maleficium --mcp ended');
      const answer: Answer = JSON.parse(value);
      if (answer.id === id) return answer;
    }
  }

  private send(message: object) {
    this.program.stdin?.write(`${JSON.stringify({ jsonrpc: '2.0', ...message })}\n`);
  }
}
