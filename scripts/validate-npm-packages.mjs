import { mkdir, mkdtemp, readFile, readdir, realpath, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { basename, join, resolve } from "node:path"
import { spawnSync } from "node:child_process"
import { nativePackage, nativePackages, pack, packNativePackage, run, runtimeTargets } from "./native-packages.mjs"

const repository = resolve(import.meta.dirname, "..")
const packaged = process.argv[2] === "--tarballs"
const target = packaged ? process.argv[4] : runtimeTargets[`${process.platform}-${process.arch}`]
if (!target) throw new Error(`cannot validate native npm package for ${process.platform}-${process.arch}`)
const native = nativePackage(target)

// Every consumer must resolve the packaged binary, not a developer's local build.
delete process.env.TERMA_BINARY

const temp = await realpath(await mkdtemp(join(tmpdir(), "terma-npm-validation-")))
try {
  const { clientTarball, cliTarball, nativeTarball } = await inputTarballs(temp)
  verifyDependencyVersion(clientTarball, nativeTarball)
  verifyDependencyVersion(cliTarball, nativeTarball)
  const installableClient = await packageWithLocalNative(temp, clientTarball, nativeTarball)
  const installableCli = await packageWithLocalNative(temp, cliTarball, nativeTarball)
  await validateCliConsumer(join(temp, "cli-consumer"), installableCli, archiveManifest(cliTarball).version)
  await validateBunConsumer(join(temp, "bun-consumer"), installableClient)
  const current = archiveManifest(clientTarball).devDependencies
  await validateNodeConsumer(join(temp, "vitest-5-consumer"), installableClient, {
    ...current, vitest: "^5.1.2",
  })
  await validateNodeConsumer(join(temp, "vitest-3-consumer"), installableClient, {
    "@types/node": "^24.0.0",
    typescript: "^5.9.0",
    vitest: "^3.2.4",
  })
  console.log(`validated ${basename(clientTarball)} and ${basename(cliTarball)} with automatic ${basename(nativeTarball)} install`)
} finally {
  if (!process.env.TERMA_KEEP_NPM_VALIDATION_TEMP) {
    await rm(temp, { recursive: true, force: true })
  }
}

function verifyDependencyVersion(clientTarball, nativeTarball) {
  const client = archiveManifest(clientTarball)
  const packagedNative = archiveManifest(nativeTarball)
  const declared = client.optionalDependencies?.[native.name]
  if (packagedNative.name !== native.name || declared !== packagedNative.version || client.version !== packagedNative.version) {
    throw new Error(`${client.name}@${client.version} declares ${native.name}@${declared}, but tarball is ${packagedNative.name}@${packagedNative.version}`)
  }
}

function archiveManifest(tarball) {
  return JSON.parse(run("tar", ["-xOf", tarball, "package/package.json"], repository))
}

async function inputTarballs(temp) {
  if (packaged) {
    const tarballs = resolve(process.argv[3])
    const files = await readdir(tarballs)
    return {
      nativeTarball: join(tarballs, required(files, native.name)),
      clientTarball: join(tarballs, required(files, "@reyamira/terma-test")),
      cliTarball: join(tarballs, required(files, "@reyamira/terma")),
    }
  }
  const tarballs = join(temp, "tarballs")
  await mkdir(tarballs, { recursive: true })
  return {
    nativeTarball: await packNativePackage(
      target,
      resolve(process.argv[2] ?? join(repository, "target/release/terma")),
      tarballs,
    ),
    clientTarball: pack(join(repository, "packages/test"), tarballs),
    cliTarball: pack(join(repository, "packages/cli"), tarballs),
  }
}

async function packageWithLocalNative(temp, tarball, nativeTarball) {
  const staging = join(temp, `${basename(tarball, ".tgz")}-package`)
  const output = join(temp, "installable")
  await mkdir(staging, { recursive: true })
  await mkdir(output, { recursive: true })
  run("tar", ["-xzf", tarball, "-C", staging], temp)
  const directory = join(staging, "package")
  const manifestPath = join(directory, "package.json")
  const manifest = JSON.parse(await readFile(manifestPath, "utf8"))
  if (!(native.name in manifest.optionalDependencies)) {
    throw new Error(`${manifest.name} does not declare ${native.name} as an optional dependency`)
  }
  manifest.optionalDependencies = { [native.name]: `file:${nativeTarball}` }
  await writeFile(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`)
  return pack(directory, output, true)
}

function required(files, name) {
  // The CLI tarball shares its prefix with every other package in the release.
  const prefix = name.slice(1).replace("/", "-") + "-"
  const matches = files.filter(file => file.startsWith(prefix) && /^\d+\.\d+\.\d+.*\.tgz$/.test(file.slice(prefix.length)))
  if (matches.length !== 1) throw new Error(`expected one ${name} tarball, found ${matches.length}`)
  return matches[0]
}

async function validateCliConsumer(directory, cli, version) {
  const home = join(directory, "home")
  const cache = join(directory, "cache")
  const prefix = join(directory, "prefix")
  const npxDirectory = join(directory, "npx")
  await mkdir(home, { recursive: true })
  await mkdir(npxDirectory, { recursive: true })
  const userconfig = join(directory, "npmrc")
  const globalconfig = join(directory, "global-npmrc")
  await writeFile(userconfig, "")
  await writeFile(globalconfig, "")
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^npm_config_/i.test(key)))
  Object.assign(env, {
    HOME: home,
    XDG_CONFIG_HOME: join(home, "config"),
    XDG_CACHE_HOME: join(home, "cache"),
    XDG_DATA_HOME: join(home, "data"),
    XDG_STATE_HOME: join(home, "state"),
    XDG_RUNTIME_DIR: join(directory, "runtime"),
    TERMA_RUNTIME_DIR: join(directory, "runtime"),
    npm_config_cache: cache,
    npm_config_userconfig: userconfig,
    npm_config_globalconfig: globalconfig,
    npm_config_audit: "false",
    npm_config_fund: "false",
    npm_config_update_notifier: "false",
    npm_config_include: "optional",
  })
  const execute = (command, args, cwd = directory, input) => {
    const result = spawnSync(command, args, {
      cwd, env, input, encoding: "utf8", timeout: 15_000, killSignal: "SIGKILL",
    })
    if (result.error || result.status !== 0) {
      throw new Error(`${command} ${args.join(" ")} failed:\n${result.error ?? ""}\n${result.stdout}\n${result.stderr}`)
    }
    return result.stdout.trim()
  }
  const verifyVersion = output => {
    if (output.split(/\s+/).at(-1) !== version) throw new Error(`expected terma ${version}, got ${output}`)
  }
  execute("npm", [
    "install", "--global", "--prefix", prefix, "--offline", "--ignore-scripts", cli,
  ])
  const binary = join(prefix, "bin", "terma")
  if (await realpath(binary) !== join(prefix, "lib/node_modules/@reyamira/terma/bin/terma.mjs")) {
    throw new Error("global terma bin does not point to @reyamira/terma")
  }
  verifyVersion(execute(binary, ["--version"]))
  // Use a fresh directory and cache, not a workspace bin or an installed terma.
  const npxArgs = ["--offline", "--yes", "--ignore-scripts", `--package=${cli}`]
  const npxBinary = execute("npx", [...npxArgs, "--call", "command -v terma"], npxDirectory)
  if (!npxBinary.startsWith(`${cache}/_npx/`)
      || !(await realpath(npxBinary)).endsWith("/node_modules/@reyamira/terma/bin/terma.mjs")) {
    throw new Error(`npx did not resolve the isolated @reyamira/terma bin: ${npxBinary}`)
  }
  verifyVersion(execute("npx", [...npxArgs, "--", "terma", "--version"], npxDirectory))

  const protocolVersion = "2025-11-25"
  const initialize = JSON.stringify({
    jsonrpc: "2.0",
    id: 1,
    method: "initialize",
    params: { protocolVersion, capabilities: {}, clientInfo: { name: "terma-npm-validation", version: "1.0.0" } },
  })
  const output = execute("npx", [...npxArgs, "--", "terma", "mcp"], npxDirectory, initialize + "\n")
  const { jsonrpc, id, result } = JSON.parse(output)
  if (jsonrpc !== "2.0" || id !== 1 || result?.protocolVersion !== protocolVersion
      || result.serverInfo?.name !== "terma" || result.serverInfo.version !== version) {
    throw new Error(`unexpected MCP initialize response: ${output}`)
  }
}

async function validateBunConsumer(directory, client) {
  await mkdir(directory, { recursive: true })
  await writeFile(join(directory, "package.json"), JSON.stringify({
    private: true,
    type: "module",
    dependencies: {
      "@reyamira/terma-test": `file:${client}`,
    },
  }, null, 2))
  await writeFile(join(directory, "client.test.ts"), `import { expect, test } from "bun:test"
import { Terma } from "@reyamira/terma-test"

test("resolves the installed native binary", async () => {
  await using client = await Terma.make()
  await using session = await client.launch({ command: ["sh", "-c", "printf bun-packed; read -r line"] })
  await session.screen.waitForText("bun-packed", { timeoutMs: 2_000 })
  expect(await session.screen.text({ settleMs: 10, deadlineMs: 2_000 })).toBe("bun-packed")
})
`)
  run("bun", ["install"], directory)
  run("bun", ["test", "client.test.ts"], directory)
}

async function validateNodeConsumer(directory, client, tools) {
  await mkdir(directory, { recursive: true })
  await writeFile(join(directory, "package.json"), JSON.stringify({
    private: true,
    type: "module",
    scripts: { test: "vitest run" },
    dependencies: {
      "@reyamira/terma-test": `file:${client}`,
      "@types/node": tools["@types/node"],
      typescript: tools.typescript,
      vitest: tools.vitest,
    },
  }, null, 2))
  await writeFile(join(directory, "tsconfig.json"), JSON.stringify({
    compilerOptions: {
      strict: true,
      noEmit: true,
      target: "ESNext",
      module: "NodeNext",
      moduleResolution: "NodeNext",
      skipLibCheck: true,
      types: ["node", "vitest"],
    },
  }, null, 2))
  await writeFile(join(directory, "client.test.ts"), `import { describe, expect, test } from "vitest"
import { Terma, type Session, type SemanticCountMatch, type SemanticFilterOptions, type SemanticItem, type SemanticLocator, type SemanticMatch, type SemanticRelative, type SemanticSelector } from "@reyamira/terma-test"
import { extendTermaMatchers } from "@reyamira/terma-test/vitest"
extendTermaMatchers(expect)

// Compile these signatures against both supported Vitest declaration shapes.
async function typedDiscovery(session: Session) {
  const byRole = session.getByRole("button", { name: "Save Changes" })
  const byLabel = session.getByLabel("Save Changes")
  const scoped = session.getByRole("dialog", { name: "Profile" }).getByLabel("Save Changes")
  const idScoped = session.locator("profile").getByRole("button", { name: "Save Changes" })
  const indexed = session.getByRole("row").nth(1).getByLabel("Delete").nth(0)
  const filters: SemanticFilterOptions = {
    name: "Personal Account",
    has: session.getByLabel("Owner"),
    hasNot: session.getByRole("alert"),
  }
  const filtered = session.getByRole("row").filter(filters).first().getByRole("button", { name: "Edit" })
  const last = session.getByRole("row").filter({ has: session.getByRole("cell").last() }).last()
  const relative: SemanticRelative = {
    role: "cell", has: { control: "owner" }, hasNot: { name: "Locked" },
    within: [{ role: "group", last: true, has: { name: "Accounts" } }],
  }
  const filteredSelector: SemanticSelector = {
    role: "row", has: relative, hasNot: { role: "alert" }, last: true,
    within: [{ role: "table", has: { name: "Accounts" }, hasNot: { control: "busy" }, last: true }],
  }
  await filtered.click()
  await expect(last).toHaveCount(1)
  await expect(session).toHaveSemanticState(filteredSelector, "available")
  await session.semantic.waitForCount(filteredSelector, 1)
  // @ts-expect-error Filters take locators, not raw relative selectors.
  byRole.filter({ has: { role: "cell" } })
  // @ts-expect-error Filter names are strings.
  byRole.filter({ name: 1 })
  // @ts-expect-error Unknown filter clauses are not accepted.
  byRole.filter({ role: "row" })
  // @ts-expect-error Last has no numeric argument.
  byRole.last(1)
  // @ts-expect-error A last position cannot include an index.
  const conflictingPosition: SemanticSelector = { role: "row", index: 0, last: true }
  // @ts-expect-error Exact-ID relatives cannot include filters.
  const filteredControl: SemanticRelative = { control: "owner", has: { name: "Child" } }
  // @ts-expect-error Exact-ID scopes cannot use last.
  const lastControlScope: SemanticSelector = { role: "row", within: [{ control: "table", last: true }] }
  const count: number = await indexed.count({ deadlineMs: 100 })
  const members: SemanticLocator<string>[] = await byRole.all({ deadlineMs: 100 })
  const items: SemanticItem[] = await session.semantic.all({ role: "button", index: 1, within: [{ role: "row", index: 0 }] })
  const directCount: number = await session.semantic.count("save", { deadlineMs: 100 })
  const memberControl: string | undefined = members[0]?.control
  await expect(indexed).toHaveSemanticState("enabled")
  const waitedCount: SemanticCountMatch = await byRole.waitForCount(2, { timeoutMs: 100 })
  const assertedCount: SemanticCountMatch = await indexed.assertCount(0, { deadlineMs: 100 })
  const directWaitedCount: SemanticCountMatch = await session.semantic.waitForCount("save", 1)
  const directAssertedCount: SemanticCountMatch = await session.semantic.assertCount({ role: "row" }, 3)
  const pane: 0 = assertedCount.pane
  const observedCount: number = waitedCount.count
  await expect(byRole).toHaveCount(2, { deadlineMs: 100 })
  await expect(indexed).not.toHaveCount(3)
  await expect(session).toHaveCount({ role: "row" }, 3)
  await expect(session.semantic).not.toHaveCount("save", 0, { deadlineMs: 100 })
  // @ts-expect-error Count waits do not accept element guards.
  await byRole.waitForCount(2, { element: 1 })
  // @ts-expect-error Count assertions do not accept element guards.
  await session.semantic.assertCount("save", 1, { element: 1 })
  // @ts-expect-error Count assertions do not accept wait timeouts.
  await byRole.assertCount(2, { timeoutMs: 100 })
  // @ts-expect-error Count waits do not accept assertion deadlines.
  await session.semantic.waitForCount("save", 1, { deadlineMs: 100 })
  // @ts-expect-error Counts must be numeric.
  await byRole.waitForCount("2")
  // @ts-expect-error Count matchers do not accept element guards.
  await expect(byRole).toHaveCount(2, { element: 1 })
  // @ts-expect-error Count matchers do not poll.
  await expect(session.semantic).toHaveCount("save", 1, { timeoutMs: 100 })
  // @ts-expect-error Count results do not contain a resolved element.
  const countElement = assertedCount.element
  // @ts-expect-error Read options do not support an element guard.
  await byRole.count({ element: 1 })
  // @ts-expect-error Read options do not support a polling timeout.
  await session.semantic.all("save", { timeoutMs: 100 })
  // @ts-expect-error Indexes are numeric.
  byRole.nth("1")
  // @ts-expect-error Exact-ID scopes cannot have an index.
  const indexedControl: SemanticSelector = { name: "Delete", within: [{ control: "profile", index: 0 }] }
  // @ts-expect-error Index-only selectors do not identify a collection.
  const indexOnly: SemanticSelector = { index: 0 }
  const present = await scoped.waitFor("enabled")
  const resolvedId: string = present.control
  const resolvedElement: number = present.element
  await scoped.focus(present)
  await scoped.click({ element: resolvedElement, deadlineMs: 100 })
  await expect(byRole).toHaveSemanticState("enabled", present)
  await expect(byLabel).not.toHaveSemanticState("focused")
  await expect(idScoped).toHaveSemanticState("unfocused", { deadlineMs: 100 })
  await expect(session).toHaveSemanticState({ role: "button", name: "Save Changes" }, "available")
  await expect(session.semantic).not.toHaveSemanticState("save", "disabled")
  const selectorAbsent: SemanticMatch<"absent", SemanticSelector> = await byRole.assert("absent")
  const noControl: undefined = selectorAbsent.control
  const noElement: undefined = selectorAbsent.element
  // @ts-expect-error An absent selector has no resolved control ID.
  const unresolvedId: string = selectorAbsent.control
  // @ts-expect-error An absent selector has no resolved element.
  const unresolvedElement: number = selectorAbsent.element
  const idAbsent: SemanticMatch<"absent"> = await session.locator("save").assert("absent")
  const retainedId: string = idAbsent.control
  const directId = await session.semantic.assert<"absent">("save", "absent")
  const directIdString: string = directId.control
  const directSelector = await session.semantic.waitFor({ name: "Missing" }, "absent")
  const directNoControl: undefined = directSelector.control
  // @ts-expect-error Selectors require a role or a name.
  const emptySelector: SemanticSelector = {}
  // @ts-expect-error A scope uses a control ID or role/name, never both.
  const invalidScope: SemanticSelector = { name: "Save Changes", within: [{ control: "profile", role: "dialog" }] }
  // @ts-expect-error The role argument is required even when a name is available.
  session.getByRole()
  // @ts-expect-error Unknown semantic states are not accepted by the matcher.
  await expect(byRole).toHaveSemanticState("selected")
  void [
    resolvedId, noControl, noElement, unresolvedId, unresolvedElement, retainedId,
    directIdString, directNoControl, emptySelector, invalidScope,
    count, members, items, directCount, memberControl, indexedControl, indexOnly,
    waitedCount, assertedCount, directWaitedCount, directAssertedCount, pane, observedCount, countElement,
    filters, filtered, last, relative, filteredSelector, conflictingPosition, filteredControl, lastControlScope,
  ]
}

describe("published package", () => {
  test("resolves native binary and matchers", async () => {
    await using client = await Terma.make()
    await using session = await client.launch({ command: ["sh", "-c", "printf node-packed; read -r line"] })
    await session.screen.waitForText("node-packed", { timeoutMs: 2_000 })
    await expect(session).toHaveScreenText("node-packed")
    // A missing host is not evidence for a negative assertion.
    for (const check of [
      () => expect(session).not.toHaveSemanticState("save", "available"),
      () => expect(session.locator("save")).not.toHaveSemanticState("available", { deadlineMs: 500 }),
      () => expect(session.getByRole("button", { name: "Save Changes" })).not.toHaveSemanticState("enabled", { deadlineMs: 100 }),
      () => expect(session.locator("profile").getByLabel("Save Changes")).not.toHaveSemanticState("available", { deadlineMs: 100 }),
      () => expect(session.semantic).not.toHaveSemanticState({ name: "Missing" }, "absent", { deadlineMs: 100 }),
      () => session.semantic.count("missing", { deadlineMs: 100 }),
      () => session.getByRole("button").nth(0).all({ deadlineMs: 100 }),
      () => expect(session.locator("save")).not.toHaveCount(0, { deadlineMs: 100 }),
      () => expect(session).not.toHaveCount({ role: "row" }, 0, { deadlineMs: 100 }),
      () => expect(session.semantic).not.toHaveCount("missing", 0, { deadlineMs: 100 }),
      () => session.locator("missing").waitForCount(0, { timeoutMs: 100 }),
    ]) {
      await check().then(
        () => { throw new Error("negation hid an unavailable semantic host") },
        error => expect(error).toMatchObject({ code: "REQUEST_FAILED" }),
      )
    }
  })
})
`)
  run("npm", ["install", "--ignore-scripts"], directory)
  run("npm", ["exec", "--", "tsc", "--noEmit"], directory)
  run("npm", ["test"], directory)
}
