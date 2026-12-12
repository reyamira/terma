import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { basename, join, resolve } from "node:path"
import { nativePackage, nativePackages, pack, packNativePackage, run, runtimeTargets } from "./native-packages.mjs"

const repository = resolve(import.meta.dirname, "..")
const packaged = process.argv[2] === "--tarballs"
const target = packaged ? process.argv[4] : runtimeTargets[`${process.platform}-${process.arch}`]
if (!target) throw new Error(`cannot validate native npm package for ${process.platform}-${process.arch}`)
const native = nativePackage(target)

const temp = await mkdtemp(join(tmpdir(), "terma-npm-validation-"))
try {
  const { clientTarball, nativeTarball } = await inputTarballs(temp)
  verifyDependencyVersion(clientTarball, nativeTarball)
  const installableClient = await clientWithLocalNative(temp, clientTarball, nativeTarball)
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
  console.log(`validated ${basename(clientTarball)} with automatic ${basename(nativeTarball)} install`)
} finally {
  if (!process.env.TERMA_KEEP_NPM_VALIDATION_TEMP) {
    await rm(temp, { recursive: true, force: true })
  }
}

function verifyDependencyVersion(clientTarball, nativeTarball) {
  const client = archiveManifest(clientTarball)
  const packagedNative = archiveManifest(nativeTarball)
  const declared = client.optionalDependencies?.[native.name]
  if (declared !== packagedNative.version) {
    throw new Error(`${client.name} declares ${native.name}@${declared}, but tarball is ${packagedNative.version}`)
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
      nativeTarball: join(tarballs, required(files, `terma-${target}-`)),
      clientTarball: join(tarballs, requiredClient(files)),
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
  }
}

async function clientWithLocalNative(temp, clientTarball, nativeTarball) {
  const staging = join(temp, "client-package")
  const output = join(temp, "installable")
  await mkdir(staging, { recursive: true })
  await mkdir(output, { recursive: true })
  run("tar", ["-xzf", clientTarball, "-C", staging], temp)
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

function required(files, prefix) {
  const matches = files.filter((file) => file.startsWith(prefix) && file.endsWith(".tgz"))
  if (matches.length !== 1) throw new Error(`expected one ${prefix} tarball, found ${matches.length}`)
  return matches[0]
}

function requiredClient(files) {
  return required(files, "terma-test-")
}

async function validateBunConsumer(directory, client) {
  await mkdir(directory, { recursive: true })
  await writeFile(join(directory, "package.json"), JSON.stringify({
    private: true,
    type: "module",
    dependencies: {
      "@terma/test": `file:${client}`,
    },
  }, null, 2))
  await writeFile(join(directory, "client.test.ts"), `import { expect, test } from "bun:test"
import { Terma } from "@terma/test"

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
      "@terma/test": `file:${client}`,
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
import { Terma, type Session, type SemanticCountMatch, type SemanticFilterOptions, type SemanticItem, type SemanticLocator, type SemanticMatch, type SemanticRelative, type SemanticSelector } from "@terma/test"
import { extendTermaMatchers } from "@terma/test/vitest"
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
