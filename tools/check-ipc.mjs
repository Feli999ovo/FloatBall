import { readdirSync, readFileSync } from "node:fs";

const root = new URL("../", import.meta.url);
const read = (path) => readFileSync(new URL(path, root), "utf8");
const collect = (source, pattern) => new Set(Array.from(source.matchAll(pattern), (match) => match[1]));
const contract = collect(read("src/ipc.d.ts"), /\b__TAURI_INVOKE(?:<[^\n]*>)?\(["']([\w:-]+)["']/g);
if (!contract.size) throw new Error("src/ipc.d.ts contains no generated commands");

const errors = [];
const sourceRoot = new URL("src/", root);
for (const path of readdirSync(sourceRoot, { recursive: true }).filter((name) => /\.(js|html)$/.test(name))) {
  const source = read(`src/${path}`);
  const names = collect(source, /\binvoke\(\s*["'`]([\w:-]+)["'`]/g);
  // captureAsk takes either the default screenshot command or a literal override.
  for (const name of collect(source, /\bcaptureAsk\([^\n"'`]*["'](capture_\w+)["']/g)) names.add(name);
  for (const name of names) {
    if (!contract.has(name)) errors.push(`${path}: invoke command ${name} is missing from src/ipc.d.ts`);
  }
}

// 界面测试用的假后端（tools/mock-tauri.js）必须和 src/ipc.d.ts 一一对应：
// 少实现一个，界面测试碰到就是「mock: unknown command」；多实现一个，就是在测一个不存在的命令
const mockCases = Array.from(
  read("tools/mock-tauri.js").matchAll(/^\s*case\s+["']([\w:-]+)["']\s*:/gm),
  (match) => match[1],
);
const mock = new Set(mockCases);
for (const name of mock) {
  if (!contract.has(name)) errors.push(`tools/mock-tauri.js: mock command ${name} is missing from src/ipc.d.ts`);
}
for (const name of contract) {
  if (!mock.has(name)) errors.push(`tools/mock-tauri.js: command ${name} from src/ipc.d.ts has no mock`);
}
for (const name of new Set(mockCases.filter((name, i) => mockCases.indexOf(name) !== i))) {
  errors.push(`tools/mock-tauri.js: mock command ${name} is implemented more than once`);
}
if (errors.length) {
  console.error(errors.join("\n"));
  process.exitCode = 1;
} else {
  console.log(`Checked frontend commands and ${mock.size} mock commands against ${contract.size} generated commands.`);
}
