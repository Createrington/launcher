import { spawn } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { parseArgs } from "node:util";

// A stand-in for an AI client: starts a built launcher with --mcp, as a client
// would, and makes tool calls over its pipes. The launcher has to be open, with
// the MCP server turned on in Settings, Integrations.

const DEFAULT_EXE = join(
  "target",
  "debug",
  process.platform === "win32"
    ? "createrington-launcher.exe"
    : "createrington-launcher",
);
const PROTOCOL = "2025-06-18";
const SHOWN_LETTERS = 2000;
const USAGE = `Usage:
  node scripts/mcp-call.mjs --list
  node scripts/mcp-call.mjs <tool> ['{"argument": "value"}']
  node scripts/mcp-call.mjs --file calls.json    a list of { "name", "arguments" }

Options:
  --exe <path>   the launcher to start (default ${DEFAULT_EXE})
  --full         print every answer whole, not its first ${SHOWN_LETTERS} letters`;

const { values: options, positionals } = parseArgs({
  options: {
    exe: { type: "string", default: DEFAULT_EXE },
    list: { type: "boolean", default: false },
    file: { type: "string" },
    full: { type: "boolean", default: false },
    help: { type: "boolean", default: false },
  },
  allowPositionals: true,
});

function callsAsked() {
  if (options.file) return JSON.parse(readFileSync(options.file, "utf8"));
  const [name, given] = positionals;
  if (!name) return [];
  return [{ name, arguments: given ? JSON.parse(given) : {} }];
}

const calls = callsAsked();
if (options.help || (!options.list && calls.length === 0)) {
  console.log(USAGE);
  process.exit(options.help ? 0 : 1);
}
if (!existsSync(options.exe)) {
  console.error(
    `There is no launcher at ${options.exe}. Build one, or pass --exe.`,
  );
  process.exit(1);
}

const server = spawn(options.exe, ["--mcp"], {
  stdio: ["pipe", "pipe", "inherit"],
});
const waiting = new Map();
let lastId = 0;

server.on("error", (error) => {
  console.error(`The launcher could not be started: ${error.message}`);
  process.exit(1);
});
server.on("exit", (code, signal) => {
  if (waiting.size === 0) return;
  const how = signal ? `was ended by ${signal}` : `exited with code ${code}`;
  console.error(`The launcher ${how} before it answered.`);
  process.exit(1);
});

createInterface({ input: server.stdout }).on("line", (line) => {
  const message = JSON.parse(line);
  const answered = waiting.get(message.id);
  if (answered) {
    waiting.delete(message.id);
    answered(message);
  } else {
    console.log(`told: ${line}`);
  }
});

function send(message) {
  server.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
}

function request(method, params) {
  const id = ++lastId;
  send({ id, method, params });
  return new Promise((resolve) => waiting.set(id, resolve));
}

function shown(text) {
  if (options.full || text.length <= SHOWN_LETTERS) return text;
  return `${text.slice(0, SHOWN_LETTERS)}\n... ${text.length - SHOWN_LETTERS} more letters, --full prints them`;
}

const started = await request("initialize", {
  protocolVersion: PROTOCOL,
  capabilities: {},
  clientInfo: { name: "mcp-call", version: "1" },
});
const { name, version } = started.result.serverInfo;
console.log(`${name} ${version}, protocol ${started.result.protocolVersion}`);
send({ method: "notifications/initialized" });

if (options.list) {
  const listed = await request("tools/list", {});
  const tools = listed.result.tools;
  console.log(`${tools.length} tools, ${JSON.stringify(tools).length} letters`);
  for (const tool of tools) {
    const taken = Object.keys(tool.inputSchema.properties).join(", ");
    console.log(`  ${tool.name}(${taken})`);
  }
}

for (const call of calls) {
  const from = Date.now();
  const answer = await request("tools/call", call);
  const took = Date.now() - from;
  console.log(`\n> ${call.name} ${JSON.stringify(call.arguments ?? {})}`);
  if (answer.error) {
    console.log(
      `  protocol error after ${took} ms: ${JSON.stringify(answer.error)}`,
    );
    continue;
  }
  const text = answer.result.content[0].text;
  const outcome = answer.result.isError ? "refused" : "answered";
  console.log(`  ${outcome} in ${took} ms, ${text.length} letters`);
  console.log(shown(text));
}

server.stdin.end();
